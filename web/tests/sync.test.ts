import type { Page } from "@playwright/test";
import { Google, project, refreshToken } from "./google";
import { expect, test as base } from "./world";

const test = base.extend<{ another: (more?: { account?: string; app?: boolean }) => Promise<Page> }, { google: Google }>({
  google: [
    async ({}, use) => {
      const g = await Google.start();
      await use(g);
      await g.stop();
    },
    { scope: "worker", timeout: 60_000 },
  ],
  another: async ({ google, hub }, use) => {
    const wrong: string[] = [];
    const contexts: { close(): Promise<void> }[] = [];
    await use(async ({ account = "ann", app = false } = {}) => {
      const c = await google.browser.newContext({ permissions: ["clipboard-read", "clipboard-write"] });
      contexts.push(c);
      if (app) await c.addInitScript(() => Object.assign(window, { kodescape: { app: "linux" } }));
      const page = await c.newPage();
      page.on("pageerror", (e) => wrong.push(String(e)));
      page.on("console", (m) => m.type() === "error" && !/401|403|409|400|404|ERR_|Failed to load/.test(m.text()) && wrong.push(m.text()));
      page.setDefaultTimeout(10_000);
      await page.goto(hub.signIn);
      await page.getByRole("button", { name: "Continue without a password" }).click();
      await page.getByText("Add your first server").waitFor();
      if (!app) await page.evaluate(([a, token]) => Object.assign(window.testing, { google: { uid: a, email: `${a}@example.com`, token } }), [account, refreshToken(account)] as const);
      return page;
    });
    for (const c of contexts) await c.close();
    expect(wrong).toEqual([]);
  },
});
test.skip(!Google.installed, "no Firestore emulator");
test.describe.configure({ mode: "serial" });

const dialog = (page: Page) => page.getByRole("dialog");
const nav = (page: Page, name: string) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name, exact: true }).click();
const add = (page: Page, label: string) => page.evaluate((label) => window.testing.core.create("host", { label, address: "secret-address.example" }), label);
const card = (page: Page, name: string) => page.getByRole("button", { name: `Connect to ${name}`, exact: true });
let recovery = "";
/** Pictures for looking at, only when asked for. */
const look = async (page: Page, name: string) => void (process.env.LOOK && (await page.screenshot({ path: `${process.env.LOOK}/sync-${name}.png` })));

test("the first browser sets it up", async ({ another, google, hub }) => {
  const a = await another();
  await add(a, "alpha");
  await nav(a, "Settings");
  await a.getByRole("button", { name: "Sign in with Google" }).click();
  await dialog(a).getByLabel("Configuration").fill("nonsense");
  await dialog(a).getByRole("button", { name: "Continue" }).click();
  await dialog(a).getByText("not the configuration").waitFor();
  await look(a, "project");
  await dialog(a).getByLabel("Configuration").fill(`const firebaseConfig = {\n  apiKey: "AIza-test",\n  authDomain: "x",\n  projectId: "${project}",\n};`);
  await dialog(a).getByRole("button", { name: "Continue" }).click();
  await look(a, "sign-in");
  await dialog(a).getByRole("button", { name: "Sign in with Google" }).click();
  recovery = await dialog(a).getByLabel("Recovery key").innerText();
  expect(recovery.length).toBeGreaterThan(30);
  await look(a, "key");
  await expect(dialog(a).getByRole("button", { name: "Done" })).toBeDisabled();
  await dialog(a).getByText("I have stored the key").click();
  await dialog(a).getByRole("button", { name: "Done" }).click();
  await a.getByText("Up to date, checked").waitFor();
  await a.getByText(`ann@example.com · ${project}`).waitFor();
  // It goes on after a reload.
  await a.reload();
  await nav(a, "Settings");
  await a.getByText("Up to date, checked").waitFor();
  expect(google.traffic).not.toMatch(/secret-address|alpha/);
  expect(hub.log).not.toMatch(/refresh-ann/);
});

test("another browser joins with the recovery key, and both stay in step", async ({ another, google }) => {
  const b = await another();
  await add(b, "from before");
  // The hub knows the project already.
  await nav(b, "Settings");
  await b.getByRole("button", { name: "Sign in with Google" }).click();
  await dialog(b).getByRole("radio", { name: "Recovery key" }).click();
  await dialog(b).getByLabel("Recovery key", { exact: true }).last().fill("ABCD");
  await dialog(b).getByRole("button", { name: "Open the vault" }).click();
  await expect(dialog(b).getByRole("alert")).toBeVisible();
  await dialog(b).getByLabel("Recovery key", { exact: true }).last().fill(recovery);
  await dialog(b).getByRole("button", { name: "Open the vault" }).click();
  await dialog(b).getByText("This browser is synced").waitFor();
  await dialog(b).getByRole("button", { name: "Done" }).click();
  await nav(b, "Hosts");
  await card(b, "alpha").waitFor();
  await card(b, "from before").waitFor();

  // A third is let in by the second, with a code.
  const c = await another();
  await c.getByRole("button", { name: "Get them from my other devices" }).click();
  await dialog(c).getByRole("button", { name: "Sign in with Google" }).click();
  await dialog(c).getByRole("button", { name: "Ask my other devices" }).click();
  const code = await dialog(c).getByLabel("Code", { exact: true }).innerText();
  await dialog(b).getByText("asks for the key of your vault").waitFor();
  await look(b, "knock");
  await look(c, "code");
  await dialog(b).getByLabel("Code shown on the new device").fill("0000-0000");
  await dialog(b).getByRole("button", { name: "Let it in" }).click();
  await dialog(b).getByText("not the code").waitFor();
  await dialog(b).getByLabel("Code shown on the new device").fill(code);
  await dialog(b).getByRole("button", { name: "Let it in" }).click();
  await expect(dialog(b)).toHaveCount(0);
  await dialog(c).getByText("This browser is synced").waitFor();
  await dialog(c).getByRole("button", { name: "Done" }).click();
  await card(c, "from before").waitFor();

  // A change shows up on the other within seconds, both ways, settings included.
  await add(c, "gamma");
  await card(b, "gamma").waitFor();
  await b.evaluate(() => window.testing.core.data("set_preference", { name: "appearance", text: '["light"]' }));
  await expect(c.locator("html")).toHaveAttribute("data-look", "light");
  await b.evaluate(async () => {
    const [h] = (await window.testing.core.list("host")).filter((h) => h.value.label === "alpha");
    await window.testing.core.remove(h.id);
  });
  await expect(card(c, "alpha")).toHaveCount(0);

  // Without a connection, work goes on and is sent later.
  google.online = false;
  await nav(c, "Settings");
  await c.getByText("Google cannot be reached").waitFor();
  await add(c, "made offline");
  google.online = true;
  await c.getByRole("button", { name: "Sync now" }).click();
  await c.getByText("Up to date, checked").waitFor();
  await card(b, "made offline").waitFor();

  await nav(b, "Settings");
  const holders = b.locator("section").filter({ hasText: "Who can open it" }).getByRole("listitem").filter({ hasText: /Chrome on (Linux|Mac)/ });
  await expect(holders).toHaveCount(3);
  await holders.first().scrollIntoViewIfNeeded();
  await look(b, "settings");
  await c.evaluate(() => window.testing.core.call("sync", "set_passphrase", { text: "a long enough phrase" }));
  await b.getByRole("listitem").filter({ hasText: "Passphrase" }).waitFor();
  const mine = await c.evaluate(async () => (await window.testing.core.call<{ id: string; is_this_device: boolean }[]>("sync", "holders")).find((h) => h.is_this_device)!.id);
  await b.evaluate((id) => window.testing.core.call("sync", "revoke", { id }), mine);
  await c.getByText("Waiting for the key").waitFor();
  await add(b, "not for c");
  // Until it is let in again, here with the passphrase.
  await c.getByRole("radio", { name: "Passphrase" }).click();
  await c.getByLabel("Passphrase", { exact: true }).last().fill("a long enough phrase");
  await c.getByRole("button", { name: "Open the vault" }).click();
  await c.getByText("Up to date, checked").waitFor();
  await nav(c, "Hosts");
  await card(c, "not for c").waitFor();
  expect(google.traffic).not.toMatch(/secret-address|gamma|made offline/);

  // The list of devices. One signs the other out, and has it erased.
  await nav(b, "Settings");
  const devices = b.locator("section").filter({ has: b.getByRole("heading", { name: "Devices", exact: true }) });
  await expect(devices.getByRole("list", { name: "Signed in" }).getByText("This browser")).toHaveCount(1);
  await expect(devices.getByRole("list", { name: "Signed in" }).getByText("Active now")).toHaveCount(3);
  await devices.scrollIntoViewIfNeeded();
  await look(b, "devices");
  const that = await c.evaluate(async () => (await window.testing.core.call<{ id: string; is_this_device: boolean }[]>("sync", "sessions", {})).find((s) => s.is_this_device)!.id);
  await b.evaluate((id) => window.testing.core.call("sync", "end_sessions", { ids: [id], erase: true }), that);
  await expect(card(c, "not for c")).toHaveCount(0);
  await nav(c, "Settings");
  await c.getByText("signed this one out and erased its vault").first().waitFor();
  await c.getByText("Sign in with Google to see your devices here").waitFor();

  await devices.getByRole("button", { name: "Sign out everywhere else" }).click();
  await look(b, "sign-out");
  await dialog(b).getByRole("button", { name: "Sign out", exact: true }).click();
  await b.getByText(/(is|are) signed out$/).first().waitFor();
  await expect(devices.getByRole("list", { name: "Signed in" }).getByRole("listitem")).toHaveCount(1);
  await expect(devices.getByRole("list", { name: "Activity" })).toContainText("and it was erased");
  await look(b, "activity");
});

test("another account is refused, and says what to do", async ({ another }) => {
  const e = await another({ account: "eve" });
  await nav(e, "Settings");
  await e.getByRole("button", { name: "Sign in with Google" }).click();
  // The rules to publish name this account.
  await expect(dialog(e).locator("pre")).toContainText("uid == 'eve'");
  await dialog(e).getByRole("button", { name: "Start syncing" }).click();
  await dialog(e).getByText("rules must be published").waitFor();
  await look(e, "rules");
});

test("the window of an app signs in through the user's browser", async ({ another, hub }) => {
  const a = await another({ app: true });
  await nav(a, "Settings");
  await expect(a.getByText("Signed-in browsers")).toHaveCount(0);
  const opened = a.context().waitForEvent("page");
  await a.getByRole("button", { name: "Sign in with Google" }).click();
  await a.getByRole("heading", { name: "Go on in your browser" }).waitFor();
  // In a real app this page opens in another browser, which has no session with the hub.
  const b = await opened;
  await b.getByRole("heading", { name: "Sign in to Kodescape Shell" }).waitFor();
  expect(new URL(b.url()).hash).toBe("");
  await look(b, "hand-back");
  await b.evaluate((token) => Object.assign(window.testing, { google: { uid: "ann", email: "ann@example.com", token } }), refreshToken("ann"));
  await b.getByRole("button", { name: "Sign in with Google" }).click();
  await b.getByRole("heading", { name: "You are signed in" }).waitFor();
  await dialog(a).getByText("Your vault is already in use on another device.").waitFor();
  await expect(a.getByRole("heading", { name: "Go on in your browser" })).toHaveCount(0);
  expect(hub.log).not.toMatch(/refresh-ann/);
});
