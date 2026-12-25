import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const here = import.meta.dirname;
const t = JSON.parse(readFileSync(join(here, "tokens.json"), "utf8"));

const channel = (c) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const light = (hex) => [1, 3, 5].map((i) => channel(parseInt(hex.slice(i, i + 2), 16))).reduce((s, c, i) => s + c * [0.2126, 0.7152, 0.0722][i], 0);
const contrast = (a, b) => { const [x, y] = [light(a), light(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const need = [];
for (const s of ["window", "panel", "raised", "field"]) for (const c of ["text", "textSoft", "textFaint", "accent", "ok", "warn", "bad", "info"]) need.push([c, s, 4.5]);
for (const s of ["hover", "accentSoft"]) for (const c of ["text", "textSoft"]) need.push([c, s, 4.5]);
for (const c of ["ok", "warn", "bad", "info", "accent"]) need.push([c, c + "Soft", 4.5]);
need.push(["onAccent", "accent", 4.5], ["onAccent", "accentStrong", 4.5], ["onFill", "fill", 4.5], ["onFill", "fillStrong", 4.5], ["lineStrong", "panel", 3], ["lineStrong", "field", 3]);
let wrong = 0;
for (const mode of ["light", "dark"]) {
  for (const [a, b, n] of need) {
    const c = contrast(t.color[a][mode], t.color[b][mode]);
    if (c < n) console.error(`${mode}: ${a} on ${b} is ${c.toFixed(2)}, needs ${n}`), wrong++;
  }
  for (const [k, v] of Object.entries(t.tag)) if (contrast(v[mode], t.color.raised[mode]) < 4.5) console.error(`${mode}: tag ${k}`), wrong++;
}
if (wrong) process.exit(1);

const write = (path, text) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, text); };
const kebab = (s) => s.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
const colors = (mode, p) => [
  ...Object.entries(t.color).map(([k, v]) => `${p}--${kebab(k)}: ${v[mode]};`),
  ...Object.entries(t.tag).map(([k, v]) => `${p}--tag-${k}: ${v[mode]};`),
  ...Object.entries(t.chart).map(([k, v]) => `${p}--chart-${k}: ${v[mode]};`),
].join("\n");
const fixed = ["radius", "space", "size"].flatMap((g) => Object.entries(t[g]).map(([k, v]) => `  --${g}-${k}: ${v}px;`));
// Text follows the size that people set in their browser, whose normal is 16.
fixed.push(...Object.entries(t.type).map(([k, v]) => `  --type-${k}: ${v / 16}rem;`));
fixed.push(...Object.entries(t.motion).map(([k, v]) => `  --motion-${k}: ${v}ms;`));
const swift = (hex) => "0x" + hex.slice(1);
const group = (o, name) => Object.entries(o).map(([k, v]) => `${v.about ? `    /// ${v.about}\n` : ""}    static let ${name(k)} = Color(light: ${swift(v.light)}, dark: ${swift(v.dark)})`).join("\n");
const paper = Object.fromEntries(["window", "panel", "raised", "field", "hover", "line"].map((k) => [k, t.color[k]]));
// The Apple apps take these from the system or from the surfaces.
const native = ["window", "panel", "raised", "field", "hover", "line", "lineStrong", "text", "textSoft", "textFaint", "accentStrong", "accentSoft", "fillStrong"];
const own = Object.fromEntries(Object.entries(t.color).filter(([k]) => !native.includes(k)));
const capital = (s) => s[0].toUpperCase() + s.slice(1);
write(join(here, "../apple/App/Design/Tokens.swift"), `// Made by design/build.mjs. Do not edit.
import SwiftUI

enum Look {
${group(own, (k) => k)}

${group(t.chart, (k) => "chart" + k)}

    static let tags: [(name: String, color: Color)] = [${Object.entries(t.tag).map(([k, v]) => `("${capital(k)}", Color(light: ${swift(v.light)}, dark: ${swift(v.dark)}))`).join(", ")}]

    enum Paper {
${group(paper, (k) => k).replace(/^    /gm, "        ")}
    }
    enum Radius { static let ${Object.entries(t.radius).map(([k, v]) => `${k} = ${v}.0`).join(", ")} }
}
`);
write(join(here, "../web/src/ui/tokens.css"), `/* Made by design/build.mjs. Do not edit. */
:root {
  color-scheme: dark;
${fixed.join("\n")}
${colors("dark", "  ")}
}
:root[data-look="light"] {
  color-scheme: light;
${colors("light", "  ")}
}
`);
const parts = (hex) => ({ red: "0x" + hex.slice(1, 3), green: "0x" + hex.slice(3, 5), blue: "0x" + hex.slice(5, 7), alpha: "1.000" });
const accent = (mode) => ({ idiom: "universal", ...(mode === "dark" && { appearances: [{ appearance: "luminosity", value: "dark" }] }), color: { "color-space": "srgb", components: parts(t.color.accent[mode]) } });
write(join(here, "../apple/App/Resources/Assets.xcassets/AccentColor.colorset/Contents.json"), JSON.stringify({ colors: [accent("light"), accent("dark")], info: { author: "xcode", version: 1 } }, null, 2) + "\n");
