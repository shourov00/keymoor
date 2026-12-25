import { build } from "vite";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

/** The app as it is delivered, plus the page the core tests use. */
export default async function setup() {
  const site = mkdtempSync(join(tmpdir(), "site-"));
  const root = resolve(import.meta.dirname, "..");
  await build({
    root,
    logLevel: "error",
    mode: "test",
    build: { outDir: site, emptyOutDir: true, minify: false, rolldownOptions: { input: { index: join(root, "index.html"), core: join(root, "tests/core.html") } } },
  });
  process.env.TEST_SITE = site;
}
