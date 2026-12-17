// Run with @resvg/resvg-js available to Node, then
// cargo test --locked -- --ignored regenerate_the_bundle_icon
const fs = require("node:fs");
const path = require("node:path");
const { Resvg } = require("@resvg/resvg-js");
const root = path.resolve(__dirname, "..", "assets/icon");
const svg = fs.readFileSync(path.join(root, "youtify.svg"));
function render(value) {
  return new Resvg(svg, { fitTo: { mode: "width", value } }).render().asPng();
}
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const images = sizes.map(render);
const header = Buffer.alloc(6 + 16 * sizes.length);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(sizes.length, 4);
let offset = header.length;
for (const [i, image] of images.entries()) {
  const at = 6 + 16 * i;
  header[at] = header[at + 1] = sizes[i] % 256;
  header.writeUInt16LE(1, at + 4);
  header.writeUInt16LE(32, at + 6);
  header.writeUInt32LE(image.length, at + 8);
  header.writeUInt32LE(offset, at + 12);
  offset += image.length;
}
fs.writeFileSync(path.join(root, "icon.ico"), Buffer.concat([header, ...images]));
fs.writeFileSync(path.join(root, "icon.png"), images.at(-1));
fs.writeFileSync(path.join(root, "../../site/badge/classic.png"), render(128));
