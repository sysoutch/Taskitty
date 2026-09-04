/** Copies the static assets referenced by frontend/index.html into
 *  frontend/dist/ after a Trunk build.
 *
 *  Trunk only bundles Rust output (index.html + js/wasm) and re-writes dist/ when
 *  applying its distribution — even post_build hooks run before that step, so their
 *  files get wiped. Without this copy the Tauri app (build.frontendDist =
 *  ../frontend/dist) would request ./style/tailwind.min.css, ./style/main.min.css and
 *  ./favicon.png and get 404s — i.e. an unstyled UI and a missing favicon.
 *  package.json chains `npm run dist-css` after every trunk build ("dev" and "build"). */
const fs = require("fs");
const path = require("path");

const feRoot = path.resolve(__dirname, "..", "frontend");
// [source (relative to frontend/), destination (relative to frontend/dist/)]
const files = [
    ["style/tailwind.min.css", "style/tailwind.min.css"], // compiled by the Trunk pre-build hook
    ["style/main.min.css", "style/main.min.css"],         // compiled from SCSS feature partials
    ["style/runtime-overrides.css", "style/runtime-overrides.css"], // release-safe final layout guards
    ["res/taskitty-cat-logo.png", "favicon.png"],      // browser tab / webview favicon
];

let failed = false;
for (const [fromRel, toRel] of files) {
    const from = path.join(feRoot, ...fromRel.split("/"));
    const to = path.join(feRoot, "dist", ...toRel.split("/"));
    if (!fs.existsSync(from)) {
        console.error(`copy-dist-css: missing ${from}`);
        failed = true;
        continue;
    }
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(from, to);
    console.log(`copy-dist-css: ${fromRel} -> dist/${toRel}`);
}

if (failed) process.exit(1);
