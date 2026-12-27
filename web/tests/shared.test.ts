import type { Page } from "@playwright/test";
import { Google, project, refreshToken } from "./google";
import { expect, test } from "./world";

test.skip(!Google.installed, "no Firestore emulator");

const dialog = (page: Page) => page.getByRole("dialog");
const settings = (page: Page) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name: "Settings", exact: true }).click();
const look = async (page: Page, name: string) => void (process.env.LOOK && (await page.screenshot({ path: `${process.env.LOOK}/shared-${name}.png` })));

/** As in the downloads: the project is built in, and people only sign in. */
test("people share the built-in project, each with a vault of their own", async ({ hub }) => {
  const google = await Google.start({ everyone: true });
  const wrong: string[] = [];
  const open = async (account: string, label: string) => {
    const c = await google.browser.newContext();
    await c.addInitScript((id) => Object.assign(window, { keymoor: { firebase: { project_id: id, api_key: "AIza-test" } } }), project);
    const page = await c.newPage();
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.setDefaultTimeout(10_000);
    await page.goto(hub.signIn);
    await page.getByRole("button", { name: "Continue without a password" }).click();
    await page.getByText("Add your first server").waitFor();
    await page.evaluate(([a, token]) => Object.assign(window.testing, { google: { uid: a, email: `${a}@example.com`, token } }), [account, refreshToken(account)] as const);
    await page.evaluate((label) => window.testing.core.create("host", { label, address: "secret-address.example" }), label);
    await settings(page);
    return page;
  };
  const labels = (page: Page) => page.evaluate(async () => (await window.testing.core.list("host")).map((h) => h.value.label).sort());
  try {
    const ann = await open("ann", "ann's");
    await ann.getByText("neither Keymoor nor Google").waitFor();
    await ann.getByRole("button", { name: "Use my own Firebase project" }).scrollIntoViewIfNeeded();
    await look(ann, "offer");
    await ann.getByRole("button", { name: "Sign in with Google" }).click();
    const recovery = await dialog(ann).getByLabel("Recovery key").innerText();
    await expect(dialog(ann)).not.toContainText(/console|rules|Project/);
    await look(ann, "key");
    await dialog(ann).getByText("I have stored the key").click();
    await dialog(ann).getByRole("button", { name: "Done" }).click();
    await ann.getByText("Up to date, checked").waitFor();
    await ann.getByText("ann@example.com · Keymoor’s storage").waitFor();
    await expect(ann.getByText("Session logs too")).toHaveCount(0);
    await look(ann, "settings");

    // Nobody finds a vault that is already there, and nobody gets rules to publish.
    const eve = await open("eve", "eve's");
    await eve.getByRole("button", { name: "Sign in with Google" }).click();
    await dialog(eve).getByText("I have stored the key").click();
    await dialog(eve).getByRole("button", { name: "Done" }).click();
    await eve.getByText("Up to date, checked").waitFor();

    const phone = await open("ann", "phone");
    await phone.getByRole("button", { name: "Sign in with Google" }).click();
    await dialog(phone).getByRole("radio", { name: "Recovery key" }).click();
    await dialog(phone).getByLabel("Recovery key", { exact: true }).last().fill(recovery);
    await dialog(phone).getByRole("button", { name: "Open the vault" }).click();
    await dialog(phone).getByText("This browser is synced").waitFor();
    await dialog(phone).getByRole("button", { name: "Done" }).click();
    await expect.poll(() => labels(phone)).toEqual(["ann's", "phone"]);
    await expect.poll(() => labels(ann)).toEqual(["ann's", "phone"]);
    expect(await labels(eve)).toEqual(["eve's"]);
    expect(google.traffic).not.toMatch(/secret-address|ann's/);

    await ann.evaluate((token) => Object.assign(window.testing, { google: { uid: "eve", email: "eve@example.com", token } }), refreshToken("eve"));
    const erase = async () => {
      await ann.getByRole("button", { name: "Delete my account" }).click();
      await dialog(ann).getByRole("button", { name: "Sign in and delete" }).click();
    };
    await erase();
    await ann.getByText("That is another account").waitFor();
    expect(google.deleted.size).toBe(0);
    await ann.evaluate((token) => Object.assign(window.testing, { google: { uid: "ann", email: "ann@example.com", token } }), refreshToken("ann"));
    await erase();
    await ann.getByText("everything in it are deleted").waitFor();
    await ann.getByRole("button", { name: "Sign in with Google" }).waitFor();
    expect([...google.deleted]).toEqual(["ann"]);
    await phone.getByText("was deleted from Firebase").first().waitFor();
    expect(await labels(phone)).toEqual(["ann's", "phone"]);
    await eve.getByRole("button", { name: "Sync now" }).click();
    await eve.getByText("Up to date, checked").waitFor();

    // A project of one's own is still a choice.
    await ann.getByRole("button", { name: "Use my own Firebase project" }).click();
    await dialog(ann).getByLabel("Configuration").waitFor();
    await look(ann, "own");
    expect(wrong).toEqual([]);
  } finally {
    await google.stop();
  }
});
