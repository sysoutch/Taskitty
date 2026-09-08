/** Copies the static assets referenced by frontend/index.html into
 *  frontend/dist/ after a Trunk build, and strips the dead `src/main.rs`
 *  module script that Trunk 0.21 leaves in the built index.html (the real
 *  entry point is the inline initializer Trunk injects next to it). Left in
 *  place, the tag makes the webview request /src/main.rs at startup, which
 *  404s into a text/html response and logs a "Failed to load module script"
 *  MIME error on every launch — noise that hides real console errors.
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

// Trunk 0.21 leaves the original `<script type="module" src="./src/main.rs">` tag in the
// built index.html next to the generated inline initializer (the real entry point). The
// dead tag triggers a failed module request on every launch, so remove it from dist only —
// trunk serve still needs it for dev. No-op if Trunk ever fixes its output.
const distIndex = path.join(feRoot, "dist", "index.html");
if (fs.existsSync(distIndex)) {
    const html = fs.readFileSync(distIndex, "utf8");
    const stripped = html.replace(/<script\s+type="module"\s+src="[^"]*src\/main\.rs"\s*><\/script>\s*/i, "");
    if (stripped !== html) {
        fs.writeFileSync(distIndex, stripped);
        console.log("copy-dist-css: removed dead src/main.rs module script from dist/index.html");
    }
}

if (failed) process.exit(1);
