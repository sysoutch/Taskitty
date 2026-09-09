const fs = require("fs");
const path = require("path");
const sass = require("sass");
const { build: buildPawTile } = require("./build-paw-tile");
const { build: buildFonts } = require("./build-fonts");

// Regenerate the scattered paw-print background partial (base64 SVG tile) so
// main.css/main.min.css always carry a fresh copy of frontend/res/paw*.png.
buildPawTile();

// Regenerate the bundled @font-face partial (base64 woff2 data URIs) from
// frontend/res/fonts so the compiled CSS always carries the current font files.
buildFonts();


const style = path.resolve(__dirname, "..", "frontend", "style");
const source = path.join(style, "scss", "main.scss");
for (const [file, styleMode] of [["main.css", "expanded"], ["main.min.css", "compressed"]]) {
  const result = sass.compile(source, { style: styleMode, loadPaths: [style] });
  fs.writeFileSync(path.join(style, file), result.css + "\n");
}
