// The crates also export functions for Swift, and each export keeps everything behind it alive, so those are removed.
import { execFileSync } from "node:child_process";
import { readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [wasm] = process.argv.slice(2);
const js = readFileSync(wasm.replace(/_bg\.wasm$/, ".js"), "utf8");
const module = new WebAssembly.Module(readFileSync(wasm));
const wanted = WebAssembly.Module.exports(module).map((e) => e.name).filter((n) => js.includes(`wasm.${n}`) || js.includes(`wasm["${n}"]`) || n === "memory");
const graph = wasm + ".graph.json";
writeFileSync(graph, JSON.stringify([{ name: "page", root: true, reaches: wanted.map((n) => "e_" + n) }, ...wanted.map((n) => ({ name: "e_" + n, export: n }))]));
const run = (tool, ...args) => execFileSync(join(import.meta.dirname, "../node_modules/.bin", tool), args, { stdio: ["ignore", "ignore", "inherit"] });
// Only what every current browser understands.
const features = ["bulk-memory", "bulk-memory-opt", "mutable-globals", "nontrapping-float-to-int", "sign-ext", "reference-types", "multivalue"].map((f) => "--enable-" + f);
const before = statSync(wasm).size;
run("wasm-metadce", wasm, ...features, "--graph-file", graph, "-o", wasm + ".small");
run("wasm-opt", wasm + ".small", ...features, "-Os", "--strip-debug", "--strip-producers", "-o", wasm);
rmSync(graph);
rmSync(wasm + ".small");
console.log(`core: ${wanted.length} functions, ${(before / 1e6).toFixed(1)} MB → ${(statSync(wasm).size / 1e6).toFixed(1)} MB`);
