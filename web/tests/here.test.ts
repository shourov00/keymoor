// The page as the apps for Windows, Linux and Android show it, where it may use the device around it.
import type { Page } from "@playwright/test";
import { execFile } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { createServer as createWeb } from "node:http";
import { createServer, type AddressInfo, type Socket } from "node:net";
import { join } from "node:path";
import { promisify } from "node:util";
import { root, test } from "./inside";
import { dialog, inspector, nav, open, prompt, shows } from "./steps";
import { expect, freePort, Hub } from "./world";

const chooseFiles = async (page: Page, files: { name: string; text: string | Buffer }[]) => {
  const chooser = page.waitForEvent("filechooser");
  await dialog(page).getByRole("button", { name: "Choose files" }).click();
  await (await chooser).setFiles(files.map(({ name, text }) => ({ name, mimeType: "application/octet-stream", buffer: Buffer.from(text) })));
};
const samples = join(root, "core/crates/import-core/tests");
const answer = (port: number, path = "/") => fetch(`http://127.0.0.1:${port}${path}`).then((r) => r.text(), () => "");

test("a terminal on this computer", async ({ app }) => {
  await app.getByRole("button", { name: "Terminal here" }).click();
  await shows(app, prompt);
  await app.keyboard.type("echo $((6*7))-here\n");
  await shows(app, "42-here");
  const size = () => app.evaluate(() => window.testing.sessions()[0].term.cols);
  const before = await size();
  await app.setViewportSize({ width: 1000, height: 700 });
  await expect.poll(size).toBeLessThan(before);
  await app.keyboard.type("clear; stty size\n");
  await expect.poll(async () => app.evaluate(() => { const b = window.testing.sessions()[0].term.buffer.active; return Array.from({ length: 8 }, (_, y) => b.getLine(y)?.translateToString(true)).join("\n"); })).toContain(` ${await size()}`);
  await app.keyboard.type("exit\n");
  await expect(app.getByRole("tab")).toHaveCount(0);
});

test("ports are forwarded in all three ways", async ({ app, sshd }) => {
  const web = createWeb((_, r) => r.end("behind the server"));
  const target = await freePort();
  web.listen(target, "127.0.0.1");
  await open(app, sshd);
  await nav(app, "Forwarding");
  const rule = async (kind: string, listen: number, to: number | null, name: string) => {
    await app.getByRole("button", { name: "New rule" }).first().click();
    await dialog(app).getByRole("radio", { name: kind }).click();
    await dialog(app).getByLabel("Through").selectOption({ label: "box" });
    await dialog(app).getByLabel(/listens at port/).fill(String(listen));
    if (to) await dialog(app).getByLabel("Port", { exact: true }).fill(String(to));
    await dialog(app).getByLabel("Name").fill(name);
    await dialog(app).getByRole("button", { name: "Create" }).click();
    await app.getByText(`Port ${listen} ·`).waitFor();
  };
  const [local, remote, socks] = [await freePort(), await freePort(), await freePort()];
  await rule("Local", local, target, "to there");
  await rule("Remote", remote, target, "to here");
  await rule("Dynamic", socks, null, "through it");
  expect(await answer(local)).toBe("behind the server");
  expect(await answer(remote)).toBe("behind the server");
  const through = await promisify(execFile)("curl", ["-sm", "8", "--socks5-hostname", `127.0.0.1:${socks}`, `http://localhost:${target}/`]);
  expect(through.stdout).toBe("behind the server");
  await expect(app.getByText(/1 so far/).first()).toBeVisible();
  await app.getByRole("switch", { name: "Run to there" }).click();
  await expect.poll(() => answer(local)).toBe("");
  expect(await answer(remote)).toBe("behind the server");
  web.close();
});

test("a Telnet server", async ({ app }) => {
  const port = await freePort();
  const telnet = createServer((s) => {
    s.on("error", () => {});
    s.write("login: ");
    let line = "";
    s.on("data", (d) => {
      // Skips the commands of the protocol: each is 255 and two more bytes, options have an end of their own.
      const text = d.toString("latin1").replace(/\xff\xfa[\s\S]*?\xff\xf0|\xff[\xfb-\xfe][\s\S]/g, "");
      line += text;
      if (/[\r\n]/.test(line)) (s.write(`\r\nhello ${line.trim()}\r\n`), (line = ""));
    });
  }).listen(port, "127.0.0.1");
  await app.getByRole("button", { name: "New host" }).first().click();
  const f = inspector(app);
  await f.getByLabel("Address").fill("127.0.0.1");
  await f.getByLabel("Name", { exact: true }).fill("switch");
  await f.getByRole("button", { name: "Show more" }).click();
  await f.getByText("Way to the server").click();
  await f.getByLabel("Protocol").selectOption("telnet");
  await f.getByLabel("Telnet port").fill(String(port));
  await app.getByRole("button", { name: "Save and connect" }).click();
  await shows(app, "login:");
  await app.keyboard.type("me\r");
  await shows(app, "hello me");
  telnet.close();
});

test("files of other apps come in, also with a password, and go out again", async ({ app }) => {
  await app.getByRole("button", { name: "Import" }).click();
  await dialog(app).getByLabel(/Where do I find/).selectOption("WinSCP");
  await expect(dialog(app)).toContainText("WinSCP.ini");
  await chooseFiles(app, [
    { name: "config.yaml", text: readFileSync(join(samples, "apps/tabby/config-with-vault.yaml")) },
    { name: "WinSCP.ini", text: readFileSync(join(samples, "apps/winscp/WinSCP.ini")) },
    { name: "id.ppk", text: "PuTTY-User-Key-File-3: ssh-ed25519\nNOT-A-REAL-KEY\n" },
  ]);
  await expect(dialog(app)).toContainText("Import from Tabby, WinSCP");
  await dialog(app).getByLabel("Password of the other app").fill("wrong");
  await dialog(app).getByRole("button", { name: "Read again" }).click();
  await expect(dialog(app).getByRole("alert")).toContainText("does not open them");
  await dialog(app).getByLabel("Password of the other app").fill("master");
  await dialog(app).getByRole("button", { name: "Read again" }).click();
  await expect(dialog(app).getByLabel("Password of the other app")).toHaveCount(0);
  await expect(dialog(app)).toContainText(/1 key\b/);
  await dialog(app).getByRole("button", { name: "Import", exact: true }).click();
  await app.getByRole("button", { name: "Connect to bastion" }).waitFor();

  await nav(app, "Settings");
  const saveAs = async (secrets: boolean) => {
    await app.getByRole("button", { name: "Export", exact: true }).click();
    await dialog(app).getByLabel("For").selectOption("json");
    if (secrets) await dialog(app).getByRole("switch", { name: "With passwords and private keys" }).click();
    await expect(dialog(app).getByText("The file is not encrypted.")).toHaveCount(secrets ? 1 : 0);
    const file = app.waitForEvent("download");
    await dialog(app).getByRole("button", { name: "Save file" }).click();
    return readFileSync(await (await file).path(), "utf8");
  };
  const open = await saveAs(true);
  expect(open).toContain("sample-pass");
  expect(open).toContain("NOT-A-REAL-KEY");
  const closed = await saveAs(false);
  expect(closed).toContain("web1.example.com");
  expect(closed).not.toContain("sample-pass");
  expect(closed).not.toContain("NOT-A-REAL-KEY");

  // The vault's password guards what leaves it readable.
  await app.getByRole("button", { name: "Set password" }).click();
  await dialog(app).getByLabel("New password").fill("open sesame");
  await dialog(app).getByLabel("Repeat it").fill("open sesame");
  await dialog(app).getByRole("button", { name: "Save" }).click();
  await app.getByRole("button", { name: "Export", exact: true }).click();
  await dialog(app).getByRole("switch", { name: "With passwords and private keys" }).click();
  await expect(dialog(app).getByRole("button", { name: "Save file" })).toBeDisabled();
  await dialog(app).getByLabel("Vault password").fill("guess");
  await dialog(app).getByRole("button", { name: "Save file" }).click();
  await expect(dialog(app).getByRole("alert")).toBeVisible();
  await dialog(app).getByLabel("Vault password").fill("open sesame");
  const file = app.waitForEvent("download");
  await dialog(app).getByRole("button", { name: "Save file" }).click();
  expect((await file).suggestedFilename()).toBe("keymoor.zip");
});

test("Termius is read where it is installed", async ({ page, inside }) => {
  // What the app answers on a computer with Termius, from the sample database.
  const folder = join(samples, "termius");
  const files = readdirSync(folder).map((n): [string, Buffer] => [n, readFileSync(join(folder, n))]);
  const head = Buffer.from(JSON.stringify({ key: "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=", files: files.map(([n, b]) => [n, b.length]) }));
  const length = Buffer.alloc(4);
  length.writeUInt32LE(head.length);
  await page.route("**/api/here", (r) => r.fulfill({ json: { system: "linux", shell: true, serial: [], termius: true, usb: "asks" } }));
  await page.route("**/api/here/termius", (r) => r.fulfill({ body: Buffer.concat([length, head, ...files.map(([, b]) => b)]), contentType: "application/octet-stream" }));
  await page.goto(inside.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByRole("button", { name: "Import" }).click();
  await dialog(page).getByRole("button", { name: "Read Termius" }).click();
  await expect(dialog(page)).toContainText("Import from Termius");
  await expect(dialog(page)).toContainText(/Found \d+ hosts/);
});

test("a key is made on a security key", async ({ page, inside }) => {
  const asked: { pin: string | null; application: string }[] = [];
  await page.route("**/api/here", (r) => r.fulfill({ json: { system: "linux", shell: true, serial: [], termius: false, usb: "asks" } }));
  await page.route("**/api/here/usb/make", async (r) => {
    asked.push(r.request().postDataJSON());
    await new Promise((d) => setTimeout(d, 600));
    if (asked.at(-1)!.pin === "1234") return r.fulfill({ json: { point: Array(32).fill(7), handle: [1, 2, 3] } });
    return r.fulfill({ status: 400, json: { error: "the PIN of the security key is wrong" } });
  });
  await page.goto(inside.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await nav(page, "Keys");
  await page.getByRole("button", { name: "New key" }).first().click();
  await dialog(page).getByLabel("Name").fill("Yellow key");
  await dialog(page).getByLabel("Kind").selectOption("usb_ed25519");
  await dialog(page).getByRole("switch").click();
  await dialog(page).getByRole("button", { name: "Create" }).click();
  await page.getByLabel("PIN", { exact: true }).fill("0000");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByText("Touch your security key").waitFor();
  await page.getByText("This PIN is wrong").waitFor();
  await page.getByLabel("PIN", { exact: true }).fill("1234");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByText("Key saved").waitFor();
  expect(asked.map((a) => a.application)).toEqual(["ssh:yellowkey", "ssh:yellowkey"]);
  const key = await page.evaluate(() => window.testing.core.data<{ algorithm: string }[]>("keys").catch(() => null));
  if (key) expect(JSON.stringify(key)).toContain("sk-ssh-ed25519@openssh.com");
  await expect(page.getByText("Yellow key")).toBeVisible();
});

test("cloud accounts are kept", async ({ app }) => {
  await app.getByRole("button", { name: "New host" }).first().waitFor();
  await app.keyboard.press("ControlOrMeta+k");
  await app.keyboard.press("Escape");
  await addCloud(app);
  await expect(dialog(app)).toContainText("Droplets");
  await dialog(app).getByRole("button", { name: "More for Droplets" }).click();
  await app.getByRole("menuitem", { name: "Remove" }).click();
  await app.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(app.getByText("Droplets")).toHaveCount(0);
});
async function addCloud(app: Page) {
  await app.getByRole("button", { name: "More", exact: true }).first().click();
  await app.getByRole("menuitem", { name: "Cloud accounts" }).click();
  await dialog(app).getByRole("button", { name: "Add account" }).click();
  await dialog(app).getByLabel("Name").fill("Droplets");
  await dialog(app).getByLabel("Provider").selectOption("digital_ocean");
  await dialog(app).getByLabel("Access token").fill("not-a-real-token");
  await dialog(app).getByRole("button", { name: "Save" }).click();
}

test("the monitor is put on servers, watches them and is removed", async ({ app }) => {
  const ports = (process.env.GUARD_PORT ?? "").split(",").filter(Boolean).map(Number);
  test.skip(!ports.length, "needs the server of scripts/test-hub.sh");
  test.setTimeout(150_000);
  await app.route("**/monitor/*.gz", (r) => r.fulfill({ path: join(root, "apple/App/Resources/Hub", r.request().url().split("/").pop()!), contentType: "application/gzip" }));
  await app.evaluate(async ({ ports, key }) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text: key });
    const id = await core.create("key", { label: "Laptop", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    for (const port of ports) await core.create("host", { label: `shop-${port}`, address: "127.0.0.1", port, username: "root", key_id: id } as never);
  }, { ports, key: readFileSync(process.env.GUARD_KEY!, "utf8") });
  await nav(app, "Monitor");
  const bar = app.getByRole("group", { name: "Servers with a monitor" });
  const on = (port: number) => bar.getByRole("button", { name: new RegExp(`shop-${port}$`) });
  for (const port of ports) {
    await bar.getByRole("button", { name: "This device" }).click();
    await app.getByRole("button", { name: "Install on a server" }).click();
    await dialog(app).getByText(`shop-${port}`).first().click();
    await app.getByRole("button", { name: "Trust and connect" }).click();
    await dialog(app).getByRole("button", { name: /^(Install|Connect)$/ }).click({ timeout: 30_000 });
    await app.getByText(new RegExp(`The monitor runs on shop-${port}|connected to the monitor`)).waitFor({ timeout: 90_000 });
    await dialog(app).getByRole("button", { name: "Set up over SSH" }).click();
    await expect(app.getByRole("heading", { name: `shop-${port}` })).toBeVisible({ timeout: 30_000 });
    await expect(app.locator(".verdict")).toContainText("Up for");
    await app.getByRole("button", { name: "All monitors" }).click();
  }
  await on(ports[0]).click();
  await expect(app.getByRole("button", { name: new RegExp(`^shop-${ports[0]}`) })).toBeVisible();
  await app.getByRole("tab", { name: "Notifications", exact: true }).click();
  for (const port of ports) {
    await on(port).click();
    await app.getByRole("button", { name: "More for the monitor" }).click();
    await app.getByRole("menuitem", { name: "Remove from the server" }).click();
    await dialog(app).getByRole("button", { name: "Remove" }).click();
    await expect(app.getByText(`The monitor is removed from shop-${port}`)).toBeVisible({ timeout: 30_000 });
    await expect(on(port)).toHaveCount(0);
  }
});

test("several servers have a monitor of their own", async ({ app, sshd }) => {
  test.setTimeout(90_000);
  const hubs = [await Hub.start(), await Hub.start()];
  // Takes connections and never says a word, like a server that hangs.
  const sockets = new Set<Socket>();
  const silent = createServer((s) => void sockets.add(s.on("error", () => {})));
  await new Promise<void>((r) => silent.listen(0, "127.0.0.1", r));
  try {
    await open(app, sshd);
    const known = await Promise.all(hubs.map(async (h, i) => {
      const headers = { "content-type": "application/json", origin: h.url };
      const r = await fetch(h.url + "/api/session", { method: "POST", headers, body: JSON.stringify({ key: h.signIn.split("#key=")[1], label: "test" }) });
      const cookie = r.headers.get("set-cookie")!.split(";")[0];
      const monitor = i ? { name: "Orders", kind: "web", url: "http://127.0.0.1:9", tries: 1, every: 3600 } : { name: "Backup", kind: "heartbeat", every: 86400, grace: 0 };
      expect((await fetch(h.url + "/api/monitors", { method: "POST", headers: { ...headers, cookie }, body: JSON.stringify(monitor) })).ok).toBe(true);
      return { port: h.port, cookie };
    }));
    await app.evaluate(async ({ known, silent }) => {
      const core = window.testing.core;
      const [box] = await core.list("host");
      const spare = await core.create("host", { ...box.value, label: "spare" } as never);
      const far = await core.create("host", { ...box.value, label: "far", port: silent } as never);
      await core.create("host", { ...box.value, label: "bare" } as never);
      await core.create("host", { ...box.value, label: "elsewhere", address: "192.0.2.1" } as never);
      // As the version before left it: only the one on the screen.
      await core.data("set_local", { name: "hub-on-server", text: JSON.stringify({ server: box.id, ...known[0] }) });
      await core.data("set_local", { name: "hubs-on-servers", text: JSON.stringify([{ server: spare, ...known[1] }, { server: far, port: 9, cookie: "hub=x" }]) });
    }, { known, silent: (silent.address() as AddressInfo).port });
    await app.reload();
    await nav(app, "Monitor");
    const bar = app.getByRole("group", { name: "Servers with a monitor" });
    const on = (name: string) => bar.getByRole("button", { name: new RegExp(name + "$") });
    await expect(on("box")).toHaveAttribute("aria-pressed", "true");
    await expect(app.getByRole("button", { name: /^Backup/ })).toBeVisible();
    await expect(app.getByRole("navigation", { name: "Sections" }).getByTitle("1 down")).toBeVisible();
    await on("spare").click();
    await expect(app.getByRole("button", { name: /^Orders/ })).toBeVisible();
    await expect(app.getByRole("button", { name: /^Backup/ })).toHaveCount(0);
    if (process.env.LOOK) await app.screenshot({ path: join(process.env.LOOK, "monitor-servers.png") });
    await on("This device").click();
    await expect(app.getByText("Know when something goes down")).toBeVisible();

    await bar.getByRole("button", { name: "Add server…" }).click();
    await dialog(app).getByText("bare").first().click();
    await expect(dialog(app)).toContainText("Watch bare");
    await dialog(app).getByRole("button", { name: "Cancel" }).click();
    // No hub here can be reached from there, so it gets one of its own.
    await bar.getByRole("button", { name: "Add server…" }).click();
    await dialog(app).getByText("elsewhere").first().click();
    await expect(dialog(app)).toContainText("Install the monitor");
    await dialog(app).getByRole("button", { name: "Cancel" }).click();

    await on("far").click();
    await app.getByRole("tab", { name: "Notifications", exact: true }).click();
    const more = async (what: string, answer: string) => {
      await app.getByRole("button", { name: "More for the monitor" }).click();
      await app.getByRole("menuitem", { name: what }).click();
      await dialog(app).getByRole("button", { name: answer }).click();
    };
    await more("Remove from the server", "Remove");
    await expect(app.getByText("Removing the monitor from far…")).toBeVisible();
    await expect(async () => {
      for (const s of sockets) s.destroy();
      await expect(app.getByText(/The monitor is still on far\. If you cannot reach it any more, choose “Disconnect this device”/)).toBeVisible({ timeout: 500 });
    }).toPass({ timeout: 20_000 });
    await more("Disconnect this device", "Disconnect");
    await expect(on("far")).toHaveCount(0, { timeout: 2000 });
    await expect(on("box")).toHaveAttribute("aria-pressed", "true");
    await more("Disconnect this device", "Disconnect");
    await expect(on("spare")).toHaveAttribute("aria-pressed", "true");
    await app.getByText("This device is disconnected from box").waitFor();
    await app.reload();
    await nav(app, "Monitor");
    await expect(app.getByRole("button", { name: /^Orders/ })).toBeVisible();
    await expect(bar.getByRole("button")).toHaveText(["This device", "spare", "Add server…"]);
    await app.getByRole("tab", { name: "Notifications", exact: true }).click();
    await more("Disconnect this device", "Disconnect");
    await expect(bar.getByRole("button")).toHaveText(["This device", "Add server…"]);
    await expect(app.getByRole("navigation", { name: "Sections" }).getByTitle("1 down")).toHaveCount(0);
  } finally {
    for (const s of sockets) s.destroy();
    silent.close();
    for (const h of hubs) await h.stop();
  }
});
