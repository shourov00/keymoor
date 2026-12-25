// Makes the icons of every app from public/icon.svg. Run after changing it. The mark is also in src/app/App.tsx and android/res/drawable/icon_front.xml.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { chromium } from "playwright";
const svg = readFileSync("public/icon.svg", "utf8");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const page = await browser.newPage();
const picture = async (art, size) => {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(`<style>body{margin:0}svg{display:block;width:100vw}</style>${art}`);
  return page.screenshot({ omitBackground: true });
};
// Systems that cut the corners themselves get a square.
const square = svg.replace('rx="126"', "");
// They may cut a circle, so the mark is a little smaller there.
const mask = square.replace("<g>", '<g transform="translate(46 46) scale(.82)">');
// A Mac icon has room around it.
const mac = svg.replace('viewBox="0 0 512 512"', 'viewBox="-62.1 -62.1 636.2 636.2"');
for (const [name, size, art] of [["icon-180", 180, square], ["icon-192", 192, svg], ["icon-512", 512, svg], ["icon-mask", 512, mask]]) writeFileSync(`public/${name}.png`, await picture(art, size));
const apple = "../apple/App/Resources/Assets.xcassets/AppIcon.appiconset";
writeFileSync(`${apple}/ipad.png`, await picture(square, 1024));
for (const size of [16, 32, 64, 128, 256, 512, 1024]) writeFileSync(`${apple}/mac-${size}.png`, await picture(mac, size));
writeFileSync("../desktop/linux/icon.png", await picture(svg, 512));
mkdirSync("../docs/images", { recursive: true });
writeFileSync("../docs/images/icon.png", await picture(svg, 192));

const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const pictures = [];
for (const s of sizes) pictures.push(await picture(svg, s));
const head = Buffer.alloc(6 + 16 * sizes.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(sizes.length, 4);
let at = head.length;
sizes.forEach((s, i) => {
  const o = 6 + 16 * i;
  head[o] = head[o + 1] = s % 256;
  head.writeUInt16LE(1, o + 4);
  head.writeUInt16LE(32, o + 6);
  head.writeUInt32LE(pictures[i].length, o + 8);
  head.writeUInt32LE(at, o + 12);
  at += pictures[i].length;
});
writeFileSync("../desktop/app.ico", Buffer.concat([head, ...pictures]));

const small = await picture(svg, 64);
const raw = await page.evaluate(async (data) => {
  const image = await createImageBitmap(await (await fetch(data)).blob(), { premultiplyAlpha: "none" });
  const c = new OffscreenCanvas(64, 64).getContext("2d");
  c.drawImage(image, 0, 0);
  return [...c.getImageData(0, 0, 64, 64).data];
}, `data:image/png;base64,${small.toString("base64")}`);
writeFileSync("../desktop/icon-64.rgba", Buffer.from(raw));
await browser.close();
