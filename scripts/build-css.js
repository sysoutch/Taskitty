const fs = require("fs");
const path = require("path");
const sass = require("sass");

const style = path.resolve(__dirname, "..", "frontend", "style");
const source = path.join(style, "scss", "main.scss");
for (const [file, styleMode] of [["main.css", "expanded"], ["main.min.css", "compressed"]]) {
  const result = sass.compile(source, { style: styleMode, loadPaths: [style] });
  fs.writeFileSync(path.join(style, file), result.css + "\n");
}
