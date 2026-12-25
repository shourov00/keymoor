import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test, type Hub, type Sshd } from "./world";

async function open(page: Page, hub: Hub, state = "new") {
  await page.goto(`${hub.url}/tests/core.html`);
  await expect.poll(() => page.evaluate(() => window.core && (window.core.status.problem ?? window.core.status.state))).toBe(state);
}
async function withHost(page: Page, hub: Hub, sshd: Sshd, password: string | null = null) {
  await open(page, hub);
  return page.evaluate(
    async ({ port, user, key, password }) => {
      await core.call("create", password, 0);
      core.asker = async (q) => q.ask === "host_key";
      const info = await core.data<{ public_key: string; algorithm: string }>("inspect_key", { text: key });
      const key_id = await core.create("key", { label: "test", private_key: key, public_key: info.public_key, algorithm: info.algorithm });
      return core.create("host", { label: "box", address: "127.0.0.1", port, username: user, key_id });
    },
    { port: sshd.port, user: sshd.user, key: sshd.privateKey, password },
  );
}
declare const core: Window["core"];
declare global {
  interface Window {
    text: string;
    states: string[];
    link: Awaited<ReturnType<Window["core"]["openTerminal"]>>;
  }
}
/** Opens a terminal and collects what it shows in `window.text`. */
const terminal = (page: Page, host: string, draw = true) =>
  page.evaluate(
    async ({ host, draw }) => {
      const decoder = new TextDecoder();
      Object.assign(window, { text: "", states: [] });
      window.link = await core.openTerminal(
        { host_id: host, cols: 90, rows: 30 },
        {
          output(d) {
            window.text += decoder.decode(d, { stream: true });
            if (draw) window.link?.drawn(d.length);
          },
          state: (s) => void window.states.push(s.type + ("reason" in s ? ": " + s.reason : "")),
        },
      );
    },
    { host, draw },
  );
const shows = (page: Page, text: string | RegExp) => expect.poll(() => page.evaluate(() => window.text)).toMatch(text);

test("a shell on a real server", async ({ signedIn: page, hub, sshd }) => {
  const host = await withHost(page, hub, sshd);
  await terminal(page, host);
  await expect.poll(() => page.evaluate(() => window.states)).toContain("connected");
  await page.evaluate(() => window.link.write("echo sum=$((40+2)); stty size\r"));
  await shows(page, /sum=42/);
  await shows(page, /30 90/);
  await page.evaluate(() => window.link.resize(100, 40));
  await page.evaluate(() => window.link.write("stty size\r"));
  await shows(page, /40 100/);
  await page.evaluate(() => window.link.write("exit 3\r"));
  await expect.poll(() => page.evaluate(() => window.states.at(-1))).toBe("ended");
  // The key of the server is remembered, and what was detected about it shown.
  const known = await page.evaluate(async () => [(await core.list("known_host")).length, (await core.list("host"))[0].value.icon] as const);
  expect(known[0]).toBe(1);
  expect(known[1]).toBeTruthy();
});

test("a lost connection comes back by itself", async ({ signedIn: page, hub, sshd }) => {
  const host = await withHost(page, hub, sshd);
  await terminal(page, host);
  await expect.poll(() => page.evaluate(() => window.states)).toContain("connected");
  sshd.dropConnections();
  await expect.poll(() => page.evaluate(() => window.states.filter((s) => s === "connected").length)).toBe(2);
  await page.evaluate(() => window.link.write("echo back=$((1+1))\r"));
  await shows(page, /back=2/);
});

test("a flood is held back until it is drawn", async ({ signedIn: page, hub, sshd }) => {
  const host = await withHost(page, hub, sshd);
  await terminal(page, host, false);
  await expect.poll(() => page.evaluate(() => window.states)).toContain("connected");
  await page.evaluate(() => window.link.write("head -c 50000000 /dev/zero | tr '\\0' x; echo; echo finished=$((6*7))\r"));
  await expect.poll(() => page.evaluate(() => window.text.length)).toBeGreaterThan(1 << 20);
  await page.waitForTimeout(700);
  const stuck = await page.evaluate(() => window.text.length);
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => window.text.length)).toBe(stuck);
  expect(stuck).toBeLessThan(4 << 20);
  const started = Date.now();
  await page.evaluate(() => {
    let drawn = 0;
    const tick = () => {
      const n = window.text.length;
      window.link.drawn(n - drawn);
      drawn = n;
      if (!window.text.endsWith("finished=42") && drawn < 5e7) setTimeout(tick, 0);
    };
    tick();
  });
  await expect.poll(() => page.evaluate(() => window.text.slice(-2000)), { timeout: 30000 }).toMatch(/finished=42/);
  console.log(`50 MB in ${Date.now() - started} ms`);
});

test("files go up and down unchanged", async ({ signedIn: page, hub, sshd }) => {
  const host = await withHost(page, hub, sshd);
  const dir = join(sshd.files, `t${test.info().parallelIndex}-${Date.now()}`);
  const r = await page.evaluate(
    async ({ host, dir }) => {
      const files = await core.openFiles(host);
      await files.makeDir(dir);
      const big = new Uint8Array(3_000_001).map((_, i) => (i * 7 + (i >> 9)) & 255);
      const items = [
        { path: "up/big.bin", file: new File([big], "big.bin") },
        { path: "up/sub/small.txt", file: new File(["hällo"], "small.txt") },
        { path: "up/empty", file: new File([], "empty") },
      ];
      const seen: number[] = [];
      const up = await core.transfer(
        { from: { outside: { type: "files", root: "up", items } }, to: { files: files.id, path: `${dir}/up` }, conflict: "ask" },
        (p) => seen.push(p.bytes_done),
      );
      const list = (await files.list(`${dir}/up`)).map((e) => `${e.name}:${e.kind}:${e.kind === "file" ? e.size : ""}`).sort();
      const down = await core.transfer({ from: { files: files.id, path: `${dir}/up/big.bin` }, to: { outside: { type: "download", folder: false } }, conflict: "ask" });
      const back = new Uint8Array(await down.blob!.arrayBuffer());
      const same = back.length === big.length && back.every((b, i) => b === big[i]);
      const all = await core.transfer({ from: { files: files.id, path: `${dir}/up` }, to: { outside: { type: "download", folder: true } }, conflict: "ask" });
      const zip = Array.from(new Uint8Array(await all.blob!.arrayBuffer()));
      // The same name again: a question, answered with keeping both.
      core.asker = async (q) => (q.ask === "conflict" ? { choice: "keep_both", for_all: true } : true);
      const again = await core.transfer({ from: { outside: { type: "files", root: "up", items: items.slice(1, 2) } }, to: { files: files.id, path: `${dir}/up` }, conflict: "ask" });
      const names = (await files.list(`${dir}/up/sub`)).map((e) => e.name).sort();
      await files.write(`${dir}/note.txt`, new TextEncoder().encode("one\ntwo\n"));
      const note = new TextDecoder().decode(await files.read(`${dir}/note.txt`));
      const missing = await files.read(`${dir}/nothing`).catch((e) => e.message);
      await files.close();
      return { up: up.report, list, same, zip: zip.length, zipBytes: btoa(zip.map((b) => String.fromCharCode(b)).join("")), again: again.report, names, note, missing, progress: seen.at(-1) };
    },
    { host, dir },
  );
  expect(r.up).toMatchObject({ files: 3, failed: [] });
  expect(r.list).toEqual(["big.bin:file:3000001", "empty:file:0", "sub:directory:"]);
  expect(r.same).toBe(true);
  expect(r.progress).toBe(3000007);
  expect(r.names).toEqual(["small 2.txt", "small.txt"]);
  expect(r.note).toBe("one\ntwo\n");
  expect(r.missing).toMatch(/nothing/);
  expect(readFileSync(join(dir, "up/sub/small.txt"), "utf8")).toBe("hällo");
  const zip = join(sshd.dir, `${Date.now()}.zip`);
  writeFileSync(zip, Buffer.from(r.zipBytes, "base64"));
  const { execFileSync } = await import("node:child_process");
  const names = execFileSync("python3", ["-I", "-c", "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print(sorted((i.filename,i.file_size) for i in z.infolist()))", zip], { encoding: "utf8" });
  expect(names.trim()).toBe("[('up/', 0), ('up/big.bin', 3000001), ('up/empty', 0), ('up/sub/', 0), ('up/sub/small.txt', 6)]");
});

test("the vault survives a reload, encrypted, behind its password", async ({ signedIn: page, hub, sshd }) => {
  await withHost(page, hub, sshd, "correct horse");
  await page.evaluate(() => core.call("save"));
  const stored = await page.evaluate(async () => {
    const db = await new Promise<IDBDatabase>((r) => { const q = indexedDB.open("app"); q.onsuccess = () => r(q.result); });
    const get = (k: string) => new Promise<any>((r) => { const q = db.transaction("vault").objectStore("vault").get(k); q.onsuccess = () => r(q.result); });
    const text = new TextDecoder("latin1").decode(await get("snapshot"));
    return { size: text.length, leaks: ["127.0.0.1", "PRIVATE KEY", "SQLite"].filter((s) => text.includes(s)), extractable: (await get("device")).key.extractable };
  });
  expect(stored).toMatchObject({ leaks: [], extractable: false });
  expect(stored.size).toBeGreaterThan(10000);
  await open(page, hub, "open");
  await page.evaluate(() => core.call("lock"));
  expect(await page.evaluate(() => core.list("host").catch((e) => e.kind))).toBe("locked");
  await open(page, hub, "locked");
  expect(await page.evaluate(() => core.call("unlock", "wrong").catch((e) => e.kind))).toBe("login");
  await page.evaluate(() => core.call("unlock", "correct horse"));
  expect(await page.evaluate(async () => (await core.list("host"))[0].value.label)).toBe("box");
  // A list never carries the private key; asking for that one key does.
  const key = await page.evaluate(async () => {
    const [k] = await core.list("key");
    return { listed: JSON.stringify(k), whole: (await core.get("key", k.id))!.value.private_key };
  });
  expect(key.listed).not.toContain("PRIVATE KEY");
  expect(key.whole).toContain("PRIVATE KEY");
});

test("two tabs share one vault, and a closed tab ends its terminals", async ({ signedIn: page, hub, sshd, context }) => {
  const host = await withHost(page, hub, sshd);
  const other = await context.newPage();
  await open(other, hub, "open");
  const heard = other.evaluate(() => new Promise((r) => core.on("changed", r)));
  await page.evaluate((id) => core.update("host", id, { label: "renamed" }), host);
  expect(await heard).toEqual(["host"]);
  expect(await other.evaluate(async () => (await core.list("host"))[0].value.label)).toBe("renamed");
  const mark = join(sshd.files, `alive-${Date.now()}`);
  await other.evaluate(() => void (core.asker = async (q) => q.ask === "host_key"));
  await terminal(other, host);
  await expect.poll(() => other.evaluate(() => window.states)).toContain("connected");
  await other.evaluate((f) => window.link.write(`trap 'rm -f ${f}' EXIT; touch ${f}\r`), mark);
  await expect.poll(() => existsSync(mark)).toBe(true);
  await other.close();
  await expect.poll(() => existsSync(mark)).toBe(false);
});

test("without a session nothing is relayed", async ({ page, hub, sshd }) => {
  await open(page, hub);
  const reason = await page.evaluate(async (port) => {
    await core.call("create", null, 0);
    const id = await core.create("host", { label: "x", address: "127.0.0.1", port, username: "root" });
    return core.run(id, "true").catch((e) => e.message);
  }, sshd.port);
  expect(reason).toMatch(/not signed in/);
  const post = (headers: Record<string, string>, key = "wrong") => page.request.post(`${hub.url}/api/session`, { data: { key }, headers }).then((r) => r.status());
  expect(await post({ origin: hub.url })).toBe(403);
  expect(await post({ origin: "https://evil.example" }, hub.signIn.split("#key=")[1])).toBe(403);
});
