/** Generates frontend/style/scss/base/_paw-background.scss — the app-wide paw
 *  print background. Reads the three paw silhouettes from frontend/res and
 *  scatters them (position, rotation, scale) across a repeating SVG tile with
 *  a fixed seed so every build produces the identical layout. The tile is
 *  inlined as a base64 data URI on `body::after` — a fixed, full-viewport,
 *  pointer-transparent decoration layer above the page content but below
 *  everything that floats (z-index 25: dialogs, popovers and menus start at
 *  30). Paws scattered across a form or a menu made it harder to read, so
 *  floating surfaces stay plain. Inlining follows the codebase's
 *  compile-time embedding pattern (wordmarks/sidekitty are base64 data URLs
 *  too), so no static asset pipeline is needed and it renders identically
 *  under `trunk serve` and in the embedded dist bundle. Two tiles share one
 *  scatter layout: the light-gray paws read as a soft texture on dark shells
 *  (the base :root palette and every derived dark mode) while staying nearly
 *  invisible over white cards; the light-shell themes (paper + Taskitty family)
 *  swap to the dedicated `-light-theme` paw artwork so the paws stay visible
 *  without an invert filter. Dark mode reverts to the light-gray tile. Tune
 *  OPACITY below to taste. */
const fs = require("fs");
const path = require("path");

const feRoot = path.resolve(__dirname, "..", "frontend");
const resDir = path.join(feRoot, "res");
const outPath = path.join(feRoot, "style", "scss", "base", "_paw-background.scss");

const TILE = 720; // px — one repeating tile (matches background-size)
const CELLS = 4; // 4x4 grid -> 16 paws per tile (~57 on a 1920x1080 screen)
// Dark-shell paws and their light-theme counterparts: the light tile reuses
// the exact same scatter layout, only the artwork differs.
const POPS_DARK = ["paw.png", "paw2.png", "paw3.png"];
const POPS_LIGHT = ["paw-light-theme.png", "paw2-light-theme.png", "paw3-light-theme.png"];
const OPACITY = 0.4;
// Above page content (highest in-page layer is 20), below floating surfaces (from 30).
const PAW_LAYER = 25;
// Light-shell themes: the light-gray tile has no contrast on these bright
// backgrounds, so they get the dark `-light-theme` paws instead. Kept in sync
// with THEME_OPTIONS in frontend/src/app.rs — add new light themes here too.
const LIGHT_THEMES = ["paper", "taskitty", "taskitty2", "taskitty-orange", "taskitty-purple", "taskitty-green"];

// Deterministic PRNG (mulberry32): the scatter must be stable across builds,
// otherwise the background would reshuffle on every `npm run css`.
function mulberry32(seed) {
    return function () {
        seed |= 0;
        seed = (seed + 0x6d2b79f5) | 0;
        let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

/** One paw placement: which silhouette (index into POPS_*) and where it sits. */
function layout() {
    const rand = mulberry32(0xc0ffee);
    const cell = TILE / CELLS;
    const placements = [];
    for (let gy = 0; gy < CELLS; gy++) {
        for (let gx = 0; gx < CELLS; gx++) {
            // Jittered grid: one paw per cell, offset from the center so the
            // scatter looks random without clumping or overlapping.
            placements.push({
                i: Math.floor(rand() * POPS_DARK.length),
                cx: (gx * cell + cell / 2 + (rand() - 0.5) * cell * 0.7).toFixed(1),
                cy: (gy * cell + cell / 2 + (rand() - 0.5) * cell * 0.7).toFixed(1),
                rot: Math.round((rand() - 0.5) * 120), // -60..60 deg
                scale: (0.8 + rand() * 1.1).toFixed(2), // 51..122 px from the 64px source
            });
        }
    }
    return placements;
}

/** Renders one SVG tile for a set of paw files, stamping the shared layout. */
function renderTile(pops, placements) {
    const b64 = {};
    for (const name of pops) {
        b64[name] = fs.readFileSync(path.join(resDir, name)).toString("base64");
    }

    // Each paw is defined once in <defs> (centered on the origin so rotate/
    // scale pivot around its middle) and stamped 16 times via <use>.
    const defs = pops.map((name) => {
        const id = name.replace(".png", "");
        return `      <g id="${id}"><image href="data:image/png;base64,${b64[name]}" x="-32" y="-32" width="64" height="64"/></g>`;
    }).join("\n");

    const uses = placements.map((p) => {
        const id = pops[p.i].replace(".png", "");
        return `    <use href="#${id}" transform="translate(${p.cx} ${p.cy}) rotate(${p.rot}) scale(${p.scale})"/>`;
    }).join("\n");

    const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="${TILE}" height="${TILE}" viewBox="0 0 ${TILE} ${TILE}">\n` +
        `  <defs>\n${defs}\n  </defs>\n${uses}\n</svg>`;
    return "data:image/svg+xml;base64," + Buffer.from(svg).toString("base64");
}

function build() {
    const placements = layout();
    const darkUri = renderTile(POPS_DARK, placements);
    const lightUri = renderTile(POPS_LIGHT, placements);

    const css =
        `/* GENERATED by scripts/build-paw-tile.js (runs before every sass compile via\n` +
        `   npm run css) — do not edit by hand; change the generator instead.\n` +
        `   Scattered paw-print background: a fixed full-viewport layer above the\n` +
        `   page content and below dialogs, popovers and menus (which start at\n` +
        `   z-index 30). Pointer-transparent so it never blocks interaction. */\n` +
        `body::after {\n` +
        `    content: "";\n` +
        `    position: fixed;\n` +
        `    inset: 0;\n` +
        `    z-index: ${PAW_LAYER};\n` +
        `    pointer-events: none;\n` +
        `    background-image: url("${darkUri}");\n` +
        `    background-size: ${TILE}px ${TILE}px;\n` +
        `    opacity: ${OPACITY};\n` +
        `}\n` +
        `/* Light-shell themes swap in the dedicated dark -light-theme paw\n` +
        `   artwork (same scatter layout, no invert filter). Themes are applied\n` +
        `   as data-theme on <html> by app.rs. */\n` +
        LIGHT_THEMES.map((t) => `:root[data-theme=${t}] body::after`).join(",\n") +
        ` {\n    background-image: url("${lightUri}");\n}\n` +
        `/* Dark mode reverts to the light-gray paws, which read well on the\n` +
        `   derived dark shells (data-dark is set on <html> by app.rs). */\n` +
        `:root[data-dark] body::after {\n    background-image: url("${darkUri}");\n}\n`;

    fs.writeFileSync(outPath, css);
    console.log(`build-paw-tile: wrote ${path.relative(process.cwd(), outPath)} (${(css.length / 1024).toFixed(1)} KB)`);
}

if (require.main === module) build();
module.exports = { build };
