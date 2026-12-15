// Snaps literal radius, font-size, font-weight and plain drop-shadow values in
// the Taskitty stylesheets onto the shared design tokens declared in
// frontend/style/scss/base/_tokens.scss.
//
// The styles grew view by view, so the same intent was written many ways
// (twelve corner radii, 28 font sizes down to 7px, eight font weights). This
// script is the one place that says which literal belongs to which token, so
// the mapping can be re-run after new styles land:
//
//   node scripts/snap-design-tokens.js          rewrite the files
//   node scripts/snap-design-tokens.js --check  only report what would change
//
// It only touches whole declarations it fully understands; anything with
// calc(), an existing var() or an unusual shape is left alone.
const fs = require("fs");
const path = require("path");

const STYLE_DIR = path.resolve(__dirname, "..", "frontend", "style");
const SCSS_DIR = path.join(STYLE_DIR, "scss");

// Generated partials (base64 fonts, paw tile) and the token source itself.
const SKIPPED_FILES = new Set(["_fonts.scss", "_paw-background.scss", "_tokens.scss"]);

// Radii: [largest px value that still maps here, token]. Hairline radii
// (0-3px) stay literal: they round 2-6px tall bars, not surfaces.
const RADIUS_KEEP_LITERAL_MAX = 3;
const RADIUS_STEPS = [
  [4, "var(--radius-xs)"],
  [6, "var(--radius-sm)"],
  [9, "var(--radius-md)"],
  [13, "var(--radius-lg)"],
  [18, "var(--radius-xl)"],
  [28, "var(--radius-2xl)"],
  [Infinity, "var(--radius-pill)"],
];

// Font sizes: nothing below 11px survives, the rest snap to an 8-step scale.
const FONT_SIZE_STEPS = [
  [10.99, "var(--fs-2xs)"],
  [12.24, "var(--fs-xs)"],
  [13.74, "var(--fs-sm)"],
  [14.49, "var(--fs-md)"],
  [17.49, "var(--fs-lg)"],
  [20.99, "var(--fs-xl)"],
  [24.99, "var(--fs-2xl)"],
  [Infinity, "var(--fs-3xl)"],
];

// Quicksand ships weights 300-700, so 750/800/850 already rendered as 700.
const FONT_WEIGHT_STEPS = [
  [549, null], // 300-500 keep their literal
  [699, "var(--fw-semibold)"],
  [Infinity, "var(--fw-bold)"],
];

// Plain black drop shadows, bucketed by blur radius.
const SHADOW_STEPS = [
  [4, "var(--shadow-xs)"],
  [12, "var(--shadow-sm)"],
  [30, "var(--shadow-md)"],
  [60, "var(--shadow-lg)"],
  [Infinity, "var(--shadow-xl)"],
];

const PX_VALUE = /(-?\d*\.?\d+)px/g;
const PLAIN_SHADOW = /^0 (-?\d*\.?\d+)px (\d*\.?\d+)px rgba\(\s*0\s*,\s*0\s*,\s*0\s*,\s*\.?\d*\.?\d+\s*\)$/;

function pickStep(steps, value) {
  return steps.find(([max]) => value <= max)[1];
}

function snapRadius(value) {
  if (/var\(|calc\(|%/.test(value)) return value;
  return value.replace(PX_VALUE, (literal, number) => {
    const px = Number(number);
    return px <= RADIUS_KEEP_LITERAL_MAX ? literal : pickStep(RADIUS_STEPS, px);
  });
}

function snapFontSize(value) {
  const match = /^(\d*\.?\d+)px$/.exec(value);
  return match ? pickStep(FONT_SIZE_STEPS, Number(match[1])) : value;
}

function snapFontWeight(value) {
  if (!/^\d+$/.test(value)) return value;
  return pickStep(FONT_WEIGHT_STEPS, Number(value)) || value;
}

function snapShadow(value) {
  const match = PLAIN_SHADOW.exec(value);
  return match ? pickStep(SHADOW_STEPS, Number(match[2])) : value;
}

const SNAPPERS = [
  [/^border(?:-(?:top|bottom|start|end)-(?:left|right|start|end))?-radius$/, snapRadius],
  [/^font-size$/, snapFontSize],
  [/^font-weight$/, snapFontWeight],
  [/^box-shadow$/, snapShadow],
];

// Matches one `property: value` declaration, in both the multi-line SCSS
// partials and the one-rule-per-line runtime-overrides.css.
const DECLARATION = /([{;\s])([a-z-]+)(\s*:\s*)([^;{}]+?)(\s*(?:!important)?\s*)(?=[;}])/g;

function snapSource(source) {
  let changes = 0;
  const output = source.replace(DECLARATION, (whole, lead, property, colon, value, tail) => {
    const snapper = SNAPPERS.find(([pattern]) => pattern.test(property));
    if (!snapper) return whole;
    const snapped = snapper[1](value.trim());
    if (snapped === value.trim()) return whole;
    changes += 1;
    return `${lead}${property}${colon}${snapped}${tail}`;
  });
  return { output, changes };
}

function collectFiles() {
  const files = [path.join(STYLE_DIR, "runtime-overrides.css")];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".scss") && !SKIPPED_FILES.has(entry.name)) files.push(full);
    }
  };
  walk(SCSS_DIR);
  return files;
}

function main() {
  const checkOnly = process.argv.includes("--check");
  let total = 0;
  for (const file of collectFiles()) {
    const source = fs.readFileSync(file, "utf8");
    const { output, changes } = snapSource(source);
    if (!changes) continue;
    total += changes;
    console.log(`${String(changes).padStart(4)}  ${path.relative(STYLE_DIR, file)}`);
    if (!checkOnly) fs.writeFileSync(file, output);
  }
  console.log(`${total} declaration(s) ${checkOnly ? "would change" : "snapped to tokens"}`);
  if (checkOnly && total) process.exitCode = 1;
}

main();
