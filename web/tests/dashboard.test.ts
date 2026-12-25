import type { Page } from "@playwright/test";
import { appendFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { join } from "node:path";
import { busyServer } from "./busy";
import { expect, Hub, test as base, type Sshd } from "./world";

const look = process.env.LOOK;
base.skip(process.platform !== "linux", "the dashboard reads /proc of the server, which is this computer");
const test = base.extend<{ dash: Page }, { busy: Sshd }>({
  busy: [async ({}, use) => { const s = await busyServer(); await use(s); s.stop(); }, { scope: "worker" }],
  dash: async ({ page, busy, hub }, use) => {
    const wrong: string[] = [];
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.on("console", (m) => m.type() === "error" && !/401/.test(m.text()) && wrong.push(m.text()));
    page.setDefaultTimeout(8000);
    await open(page, busy, hub);
    await use(page);
    expect(wrong).toEqual([]);
  },
});
async function open(page: Page, s: Sshd, hub: Hub) {
  await page.goto(hub.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await page.evaluate(async ({ port, user, key }) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text: key });
    const id = await core.create("key", { label: "Laptop", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    await core.create("host", { label: "shop", address: "127.0.0.1", port, username: user, key_id: id, icon: "ubuntu" } as never);
  }, { port: s.port, user: s.user, key: s.privateKey });
  await page.getByRole("button", { name: "Connect to shop" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Dashboard" }).click();
  await page.getByRole("button", { name: "Trust and connect" }).click();
  await page.getByRole("status").getByText("Live", { exact: true }).waitFor();
}
const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true }).click();
const shot = async (page: Page, name: string, full = false) => {
  if (!look) return;
  mkdirSync(look, { recursive: true });
  await page.waitForTimeout(400);
  await page.screenshot({ path: join(look, name + ".png"), fullPage: full });
};

test("live numbers, and a process is ended", async ({ dash }) => {
  await expect(dash.getByRole("meter", { name: "Processor", exact: true })).toBeVisible();
  await expect(dash.getByRole("img", { name: /^Network\. In: / })).toBeVisible();
  const memory = dash.getByRole("region", { name: "Memory" });
  await memory.getByRole("button", { name: "Memory as a table" }).click();
  await expect.poll(() => memory.locator("tbody tr").count(), { timeout: 12000 }).toBeGreaterThan(2);
  // The tooltip follows the pointer, and the keyboard.
  await dash.getByRole("img", { name: /^Processor\. / }).focus();
  await dash.keyboard.press("End");
  await expect(dash.locator(".tip")).toContainText("waiting for disks");

  const child = spawn("python3", ["-c", "import time\nwhile time.time(): pass"]);
  try {
    await dash.getByPlaceholder("Filter processes").fill(String(child.pid));
    await dash.getByRole("button", { name: "More for python3" }).click();
    await dash.getByRole("menuitem", { name: "End", exact: true }).click();
    const gone = new Promise((r) => child.once("exit", (_, signal) => r(signal)));
    await dash.getByRole("dialog").getByRole("button", { name: "End" }).click();
    expect(await gone).toBe("SIGTERM");
  } finally {
    child.kill("SIGKILL");
  }
});

test("a log is followed, filtered and searched", async ({ dash, busy }) => {
  const path = join(busy.dir, "home/logs/shop.log");
  await tab(dash, "Logs");
  await dash.getByLabel("Log", { exact: true }).selectOption({ label: (await dash.getByRole("option", { name: /shop\.log/ }).textContent())! });
  const lines = dash.getByLabel("Lines");
  await expect(lines).toContainText("Order 4412 failed");
  appendFileSync(path, `${new Date().toISOString()} ERROR The disk is on fire\n`);
  await expect(lines.getByText("The disk is on fire")).toBeInViewport();
  await dash.getByRole("radio", { name: "Errors" }).click();
  await expect(lines).not.toContainText("Order 4413 paid");
  await dash.getByRole("radio", { name: "All" }).click();
  // JSON opens into readable lines.
  await lines.getByText('"order":4411').last().click();
  await expect(lines.locator(".open")).toContainText('"items": 3');
  const field = dash.getByPlaceholder(/Filter, or press Enter/);
  await field.fill("on FIRE");
  await expect(lines.locator(".logline")).toHaveCount(1);
  await field.press("Enter");
  await expect(dash.getByText(/1 line with “on FIRE”/)).toBeVisible();
  await dash.getByRole("button", { name: "Back to live" }).click();
  // Pausing keeps the lines still; nothing gets lost.
  await dash.getByRole("button", { name: "Pause" }).click();
  appendFileSync(path, "INFO while paused\n");
  await dash.waitForTimeout(1200);
  await expect(lines).not.toContainText("while paused");
  await dash.getByRole("button", { name: "Go on" }).click();
  await expect(lines).toContainText("while paused");
  const saved = dash.waitForEvent("download");
  await dash.getByRole("button", { name: "Save what is shown" }).click();
  expect(readFileSync(await (await saved).path(), "utf8")).toContain("while paused");
  // The system's own journal, with the program that wrote each line.
  await dash.getByLabel("Log", { exact: true }).selectOption({ label: "Everything (system journal)" });
  await expect(lines).toContainText("nginx connect() failed");
});

test("visitors and logins are counted", async ({ dash }) => {
  await tab(dash, "Web traffic");
  await expect(dash.getByLabel("Log of the web server")).toContainText("shop.access.log");
  await expect(dash.getByRole("img", { name: /^Requests\. Answered/ })).toBeVisible();
  await expect(dash.getByRole("region", { name: "Asked for but missing" })).toContainText("/wp-login.php");
  await expect(dash.getByRole("region", { name: "Addresses" })).toContainText("198.51.100.7");
  await expect(dash.locator(".chart", { hasText: "With server errors" })).toContainText("/api/orders");
  await dash.getByRole("radio", { name: "All", exact: true }).click();
  await expect(dash.locator(".tile", { hasText: "Requests" })).toContainText("4,000");
  await tab(dash, "Logins");
  await expect(dash.getByRole("region", { name: "Failed attempts by address" })).toContainText("45.148.10.7");
  await expect(dash.getByRole("region", { name: "Names they tried" })).toContainText("oracle");
  await expect(dash.locator(".chart", { hasText: "Who logged in" })).toContainText("192.0.2.10");
});

test("containers and ports, and a container is started", async ({ dash, busy }) => {
  await tab(dash, "Services");
  const row = dash.getByRole("row", { name: /mailer/ });
  await expect(row).toContainText("Stopped");
  await row.getByRole("button", { name: "More for mailer" }).click();
  await dash.getByRole("menuitem", { name: "Start" }).click();
  await expect(row).toContainText("Running");
  expect(existsSync(join(busy.dir, "started"))).toBe(true);
  await expect(dash.getByRole("row", { name: /postgres 5432|5432.*postgres/ })).toContainText("This server only");
  await dash.getByRole("button", { name: "More for shop-web" }).click();
  await dash.getByRole("menuitem", { name: "Show its log" }).click();
  await expect(dash.getByLabel("Lines")).toContainText("GET /health 200");
});

test("a lost connection comes back", async ({ dash, busy }) => {
  busy.dropConnections();
  await expect(dash.getByText("Not connected")).toBeVisible();
  await expect(dash.getByRole("status").getByText("Live", { exact: true })).toBeVisible({ timeout: 15000 });
});

for (const [name, size, light] of [["mac-dark", [1440, 900], false], ["mac-light", [1440, 900], true], ["ipad-dark", [1180, 820], false], ["phone-light", [393, 760], true]] as const)
  test(`pictures ${name}`, async ({ browser, busy, hub }) => {
    test.skip(!look, "LOOK is not set");
    test.setTimeout(60_000);
    const touch = name[0] !== "m";
    const context = await browser.newContext({ viewport: { width: size[0], height: size[1] }, hasTouch: touch, isMobile: touch, colorScheme: light ? "light" : "dark", deviceScaleFactor: Number(process.env.LOOK_SCALE ?? 1) });
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    await open(page, busy, hub);
    await page.waitForTimeout(12000);
    if (!touch) await page.getByRole("img", { name: /^Network\. In/ }).hover();
    for (const t of ["Overview", "Logs", "Web traffic", "Logins", "Services"]) {
      if (t !== "Overview") await tab(page, t);
      await page.waitForTimeout(1500);
      await shot(page, `${name}-${t}`);
      await page.locator(".dash").evaluate((d) => (d.scrollTop = d.clientHeight - 60));
      await shot(page, `${name}-${t}-2`);
      await page.locator(".dash").evaluate((d) => (d.scrollTop = 0));
    }
    await context.close();
  });
