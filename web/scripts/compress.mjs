// A compressed copy beside every file worth it. The hub sends those; the apps do without, as their page is on the device.
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { promisify } from "node:util";
import { brotliCompress, constants } from "node:zlib";

const dist = join(import.meta.dirname, "../dist");
const files = readdirSync(dist, { recursive: true }).map((f) => join(dist, f)).filter((f) => /\.(js|css|html|svg|wasm|webmanifest)$/.test(f) && statSync(f).size > 1000);
const sizes = await Promise.all(files.map(async (f) => {
  const all = readFileSync(f);
  const small = await promisify(brotliCompress)(all, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 24, [constants.BROTLI_PARAM_SIZE_HINT]: all.length } });
  writeFileSync(f + ".br", small);
  return [all.length, small.length];
}));
const sum = (i) => (sizes.reduce((s, x) => s + x[i], 0) / 1e6).toFixed(1);
console.log(`compressed: ${sum(0)} MB → ${sum(1)} MB`);
