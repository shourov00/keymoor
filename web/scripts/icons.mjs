// Run after changing public/icon.svg.
import { readFileSync } from "node:fs";
import { chromium } from "playwright";
const svg = readFileSync("public/icon.svg", "utf8");
const browser = await chromium.launch();
const page = await browser.newPage();
for (const [name, size, square] of [["icon-180", 180, true], ["icon-192", 192, false], ["icon-512", 512, false], ["icon-mask", 512, true]]) {
  await page.setViewportSize({ width: size, height: size });
  // Systems that cut the corners themselves get a square, with the mark a little smaller.
  const art = square ? svg.replace('rx="112"', "").replace("<g ", '<g transform="translate(46 46) scale(.82)" ') : svg;
  await page.setContent(`<style>body{margin:0}svg{display:block;width:100vw}</style>${art}`);
  await page.screenshot({ path: `public/${name}.png`, omitBackground: true });
}
await browser.close();
