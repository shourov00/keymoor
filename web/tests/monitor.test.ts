// What the hub watches, seen from the browser. Things really go down here.
import type { Page } from "@playwright/test";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { busyServer } from "./busy";
import { expect, Hub, test as base, type Sshd } from "./world";

const look = process.env.LOOK;
interface Site { url: string; status: number; got: { headers: Record<string, unknown>; body: Buffer }[]; server: Server }
const test = base.extend<{ app: Page; site: Site }, { busy: Sshd }>({
  busy: [async ({}, use) => { const s = await busyServer(); await use(s); s.stop(); }, { scope: "worker" }],
  site: async ({}, use) => {
    const site: Site = { url: "", status: 200, got: [], server: null as never };
    site.server = createServer((req, res) => {
      const parts: Buffer[] = [];
      req.on("data", (d) => parts.push(d)).on("end", () => {
        if (req.method === "POST") site.got.push({ headers: req.headers, body: Buffer.concat(parts) });
        res.writeHead(req.method === "POST" ? 201 : site.status).end("Welcome to the shop");
      });
    });
    await new Promise<void>((r) => site.server.listen(0, "127.0.0.1", r));
    site.url = `http://127.0.0.1:${(site.server.address() as AddressInfo).port}`;
    await use(site);
    site.server.closeAllConnections();
    site.server.close();
  },
  app: async ({ page, hub }, use) => {
    const wrong: string[] = [];
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.on("console", (m) => m.type() === "error" && !/401/.test(m.text()) && wrong.push(m.text()));
    page.setDefaultTimeout(8000);
    await enter(page, hub);
    await use(page);
    expect(wrong).toEqual([]);
  },
});
async function enter(page: Page, hub: Hub) {
  await page.goto(hub.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
}
const section = (page: Page) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name: "Monitor" }).click();
const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true }).click();

test("a website goes down, comes back and is edited", async ({ app, site }) => {
  await section(app);
  await app.getByRole("button", { name: "New monitor" }).click();
  await app.getByRole("menuitem", { name: "Website" }).click();
  const form = app.getByRole("complementary", { name: "New" });
  await expect(form.getByRole("button", { name: "Start watching" })).toBeDisabled();
  await form.getByLabel("Address").fill(site.url);
  await form.getByLabel("Name", { exact: true }).fill("Shop");
  await form.getByText("Messages", { exact: true }).click();
  await form.getByLabel("Down after so many failures").fill("1");
  await form.getByRole("button", { name: "Start watching" }).click();
  await expect(app.getByRole("heading", { name: "Shop" })).toBeVisible();
  const verdict = app.locator(".verdict");
  await expect(verdict).toContainText("Up for");
  await expect(app.getByRole("region", { name: "Answer time" })).toBeVisible();

  site.status = 503;
  await app.waitForTimeout(1100);
  await app.getByRole("button", { name: "Check now" }).click();
  await expect(verdict).toContainText("Down for");
  await expect(verdict).toContainText("It answered 503");
  await expect(app.locator(".incidents tbody tr")).toContainText("still");
  await expect(app.getByRole("navigation", { name: "Sections" }).getByTitle("1 down")).toBeVisible();
  await app.getByRole("button", { name: "All monitors" }).click();
  await expect(app.getByRole("status").filter({ hasText: "Shop is down" })).toBeVisible();
  await expect(app.getByText("Nobody is told")).toBeVisible();

  site.status = 200;
  await app.getByRole("button", { name: /^Shop/ }).click();
  await app.getByRole("button", { name: "Edit" }).click();
  const edit = app.getByRole("complementary", { name: "Edit" });
  await edit.getByLabel("Name", { exact: true }).fill("Shop front");
  await edit.getByRole("button", { name: "Save" }).click();
  await expect(app.getByRole("heading", { name: "Shop front" })).toBeVisible();
  await expect(verdict).toContainText("Up for");
  await app.getByRole("button", { name: "More", exact: true }).click();
  await app.getByRole("menuitem", { name: "Pause" }).click();
  await expect(verdict).toContainText("Paused");

  await app.getByRole("button", { name: "More", exact: true }).click();
  await app.getByRole("menuitem", { name: "Delete" }).click();
  await app.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect(app.getByText("Know when something goes down")).toBeVisible();
});

test("a server is watched, and the script leaves with the monitor", async ({ app, busy, hub }) => {
  test.skip(process.platform !== "linux", "a server needs Linux");
  await app.evaluate(async ({ port, user, key }) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text: key });
    const id = await core.create("key", { label: "Laptop", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    await core.create("host", { label: "shop", address: "127.0.0.1", port, username: user, key_id: id, icon: "ubuntu" } as never);
  }, { port: busy.port, user: busy.user, key: busy.privateKey });
  writeFileSync(join(busy.dir, "crontab"), "5 4 * * * something else\n");
  await app.getByRole("button", { name: "Connect to shop" }).click({ button: "right" });
  await app.getByRole("menuitem", { name: "Monitor" }).click();
  const dialog = app.getByRole("dialog", { name: "Watch shop" });
  // The user of this test is no administrator, as watching the security needs.
  await dialog.getByRole("switch", { name: /Watch its security too/ }).uncheck();
  // An address that leads nowhere leaves nothing behind.
  await dialog.getByLabel("Your hub").fill("http://127.0.0.1:9");
  await dialog.getByRole("button", { name: "Set up over SSH" }).click();
  await app.getByRole("button", { name: "Trust and connect" }).click();
  await expect(dialog.getByText("The server cannot reach the monitor.")).toBeVisible();
  const script = join(busy.dir, "home/.config/hub-agent/agent.sh");
  expect(existsSync(script)).toBe(false);
  await dialog.getByLabel("Your hub").fill(hub.url);
  await dialog.getByRole("button", { name: "Set up over SSH" }).click();
  await expect(app.getByRole("heading", { name: "shop" })).toBeVisible();
  await expect(app.locator(".verdict")).toContainText("Up for");
  expect(readFileSync(join(busy.dir, "crontab"), "utf8").split("\n").length).toBe(3);
  expect(existsSync(script)).toBe(true);

  await app.getByRole("button", { name: "More", exact: true }).click();
  await app.getByRole("menuitem", { name: "Delete" }).click();
  await app.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => readFileSync(join(busy.dir, "crontab"), "utf8")).toBe("5 4 * * * something else\n");
  expect(existsSync(script)).toBe(false);
});

test("this device and others are told", async ({ playwright, site, hub }) => {
  // The small browser of the other tests refuses all notifications.
  const browser = await playwright.chromium.launch({ channel: "chromium" });
  const context = await browser.newContext();
  const app = await context.newPage();
  app.setDefaultTimeout(8000);
  await enter(app, hub);
  await context.grantPermissions(["notifications"], { origin: hub.url });
  // Browsers without a window have no push service, so this one is ours.
  await app.evaluate((endpoint) => {
    const bytes = (t: string) => Uint8Array.from(atob(t.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0)).buffer;
    const keys = { p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", auth: "BTBZMqHH6r4Tts7J_aSIgg" };
    let now: object | null = null;
    PushManager.prototype.getSubscription = async () => now as PushSubscription;
    PushManager.prototype.subscribe = async (o) => (now = { endpoint, options: { applicationServerKey: (o!.applicationServerKey as Uint8Array).slice().buffer }, toJSON: () => ({ endpoint, keys }), unsubscribe: async () => ((now = null), true), bytes }) as never;
  }, site.url + "/push");
  await section(app);
  await tab(app, "Notifications");
  await app.getByRole("button", { name: "Turn on" }).click();
  await expect(app.getByText("This device", { exact: true }).last()).toBeVisible();
  await expect.poll(() => site.got.length).toBe(1);
  expect(site.got[0].headers["content-encoding"]).toBe("aes128gcm");

  await app.getByRole("button", { name: "Add another way" }).click();
  await app.getByRole("menuitem", { name: "Webhook" }).click();
  const dialog = app.getByRole("dialog", { name: "Webhook" });
  await dialog.getByLabel("Address").fill("nowhere");
  await dialog.getByRole("button", { name: "Save and test" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("This is not a web address.");
  await dialog.getByLabel("Name").fill("Office lamp");
  await dialog.getByLabel("Address").fill(site.url + "/hook");
  await dialog.getByRole("button", { name: "Save and test" }).click();
  await expect.poll(() => site.got.length).toBe(2);
  expect(JSON.parse(String(site.got[1].body)).title).toBe("It works");
  await app.getByRole("switch", { name: "Tell Office lamp" }).uncheck();
  await expect(app.getByRole("switch", { name: "Tell Office lamp" })).not.toBeChecked();

  // What the browser does with a message.
  const cdp = await context.newCDPSession(app);
  const registration = new Promise<string>((done) => cdp.on("ServiceWorker.workerRegistrationUpdated", ({ registrations }) => registrations[0] && done(registrations[0].registrationId)));
  await cdp.send("ServiceWorker.enable");
  await cdp.send("ServiceWorker.deliverPushMessage", { origin: hub.url, registrationId: await registration, data: JSON.stringify({ title: "Shop is down", text: "No answer.", tone: "down", monitor: 7, at: 1 }) });
  await expect.poll(() => app.evaluate(async () => (await (await navigator.serviceWorker.ready).getNotifications()).map((n) => [n.title, n.body, n.tag]))).toEqual([["Shop is down", "No answer.", "monitor-7"]]);

  for (const name of ["Office lamp", /Chrome/]) {
    await app.getByRole("button", { name: typeof name === "string" ? `More for ${name}` : /^More for .*Chrome/ }).click();
    await app.getByRole("menuitem", { name: "Remove" }).click();
    await app.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  }
  await expect(app.getByText("Nobody yet.")).toBeVisible();
  await expect(app.getByRole("button", { name: "Turn on" })).toBeVisible();
  await browser.close();
});

test("a public page, and a message opens its monitor", async ({ app, hub, browser }) => {
  const id = await app.evaluate(async () => {
    const r = await fetch("/api/monitors", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name: "Nightly backup", kind: "heartbeat", every: 86400, grace: 0 }) });
    const { id, token } = await r.json();
    await fetch(`/api/beat/${token}`);
    return id;
  });
  await section(app);
  await tab(app, "Status page");
  await app.getByRole("switch", { name: "Nightly backup" }).check();
  await app.getByLabel("Title").fill("Our servers");
  await app.getByRole("switch", { name: /Show a status page/ }).check();
  await expect(app.getByRole("link", { name: /\/status/ })).toBeVisible();
  const stranger = await (await browser.newContext()).newPage();
  await stranger.goto(hub.url + "/status");
  await expect(stranger.getByRole("heading", { name: "Our servers" })).toBeVisible();
  await expect(stranger.getByText("Nightly backup")).toBeVisible();
  await expect(stranger.getByText("Everything works")).toBeVisible();
  await stranger.context().close();
  // As when a tapped message opens the app.
  await app.goto(`${hub.url}/#monitor=${id}`);
  await app.reload();
  await expect(app.getByRole("heading", { name: "Nightly backup" })).toBeVisible();
  await expect(app.getByText("Call this address when the job is done")).toBeVisible();
  await app.evaluate((id) => Promise.all([fetch(`/api/monitors/${id}`, { method: "DELETE" }), fetch("/api/status", { method: "PUT", headers: { "content-type": "application/json" }, body: "{}" })]), id);
});

test("pictures", async ({ browser, site }) => {
  test.skip(!look);
  test.setTimeout(120_000);
  mkdirSync(look!, { recursive: true });
  const hub = await Hub.start();
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 860 }, deviceScaleFactor: 1 })).newPage();
  await enter(page, hub);
  const ids = await page.evaluate(async (url) => {
    const post = async (path: string, body: object) => (await (await fetch("/api/" + path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) })).json()).id as number;
    await post("channels", { name: "Chrome on Mac", kind: "webhook", url });
    await post("channels", { name: "Me", kind: "email", host: "smtp.example.com", port: 465, security: "tls", from: "hub@example.com", to: "me@example.com" });
    const quiet = { every: 3600, quiet_until: 9999999999 };
    return Promise.all([
      post("monitors", { ...quiet, name: "Shop", kind: "web", url, certificate_days: 14, follow: true }), post("monitors", { ...quiet, name: "Orders API", kind: "web", url: "http://127.0.0.1:9/orders", tries: 1 }),
      post("monitors", { ...quiet, name: "Database", kind: "port", host: "127.0.0.1", port: Number(new URL(url).port) }), post("monitors", { ...quiet, name: "Nightly backup", kind: "heartbeat", every: 86400, grace: 3600 }),
      post("monitors", { ...quiet, name: "shop.example.com", kind: "web", url: url + "/blog" }), post("monitors", { ...quiet, name: "web-1", kind: "server", limits: { cpu: 90, memory: 90, disk: 90, minutes: 5 } }),
    ]);
  }, site.url);
  await page.waitForTimeout(1500);
  await hub.halt();
  const db = new DatabaseSync(join(hub.dir, readdirSync(hub.dir).find((f) => /\.(db|sqlite)$/.test(f))!));
  const now = Math.floor(Date.now() / 1000);
  let seed = 7;
  const dice = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  db.exec("BEGIN");
  for (const id of ids) {
    for (let i = 1; i < 2000; i++) {
      const at = now - i * 120;
      const ms = 60 + 30 * Math.sin(i / 90) + dice() * 40 + (dice() < 0.02 ? 300 : 0);
      db.prepare("INSERT OR REPLACE INTO checks VALUES (?,?,?,?)").run(id, at, id === ids[1] && i < 9 ? 0 : i % 700 < 3 ? 0 : 1, ms);
      const cpu = 22 + 18 * Math.sin(i / 110) + dice() * 14;
      if (id === ids[5]) db.prepare("INSERT OR REPLACE INTO numbers VALUES (?,?,?,?,?,?,?,?)").run(id, at, cpu, 61 + 6 * Math.sin(i / 200) + dice(), 71, 0.6, 2e5 + dice() * 3e5, 9e5 + dice() * 9e5);
    }
    for (let i = 1; i < 24 * 88; i++) db.prepare("INSERT OR REPLACE INTO hours VALUES (?,?,?,?,?,?,?)").run(id, Math.floor(now / 3600 - i) * 3600, i % 400 < 2 ? 20 : 30, i % 400 < 2 ? 10 : 0, 30 * 80, 30, 200 + dice() * 200);
    db.prepare("INSERT INTO incidents (monitor, kind, reason, began, ended, told) VALUES (?,?,?,?,?,0)").run(id, "down", "no answer within 10 seconds", now - 86400 * 2, now - 86400 * 2 + 400);
  }
  db.exec("COMMIT");
  db.close();
  await hub.launch();
  const shot = async (name: string, full = false) => (await page.waitForTimeout(500), page.screenshot({ path: join(look!, `monitor-${name}.png`), fullPage: full }));
  await page.reload();
  await section(page);
  await page.getByText("Orders API is down").waitFor();
  await shot("list");
  await page.getByRole("button", { name: /^Shop/ }).click();
  await page.getByRole("region", { name: "Answer time" }).waitFor();
  await shot("detail");
  await page.getByRole("button", { name: "Edit" }).click();
  await shot("edit");
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.evaluate(() => document.documentElement.setAttribute("data-look", "light"));
  await page.getByRole("button", { name: "All monitors" }).click();
  await shot("list-light");
  await page.getByRole("button", { name: /^web-1/ }).click();
  await page.getByRole("region", { name: "Network" }).waitFor();
  await shot("server-light");
  await page.getByRole("button", { name: "All monitors" }).click();
  await tab(page, "Notifications");
  await shot("notify-light");
  await page.evaluate(async (ids) => fetch("/api/status", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ on: true, title: "Our servers", text: "", monitors: ids }) }), ids);
  await tab(page, "Status page");
  await shot("status-light");
  await page.evaluate(() => document.documentElement.setAttribute("data-look", "dark"));
  await page.setViewportSize({ width: 390, height: 844 });
  await tab(page, "Monitors");
  await shot("phone-list");
  await page.getByRole("button", { name: /^Orders API/ }).click();
  await shot("phone-detail");
  await page.getByRole("button", { name: "All monitors" }).click();
  await tab(page, "Notifications");
  await shot("phone-notify");
  await page.goto(hub.url + "/status");
  await shot("phone-public");
  await page.setViewportSize({ width: 1000, height: 860 });
  await shot("public");
  await page.context().close();
  await hub.stop();
});
