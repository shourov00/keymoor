import type { Page } from "@playwright/test";
import { expect, type Sshd } from "./world";

export const nav = (page: Page, name: string) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name, exact: true }).click();
export const dialog = (page: Page) => page.getByRole("dialog");
export const inspector = (page: Page) => page.getByRole("complementary");
export const screen = (page: Page, i = 0) =>
  page.evaluate((i) => {
    const b = window.testing.sessions()[i]?.term.buffer.active;
    return b ? Array.from({ length: b.length }, (_, y) => b.getLine(y)!.translateToString(true)).join("\n").trimEnd() : "";
  }, i);
export const shows = (page: Page, text: string | RegExp, i = 0) => expect.poll(() => screen(page, i)).toMatch(text);
export const mac = process.platform === "darwin";
export const prompt = /[#$%] ?$/;

export async function addHost(page: Page, sshd: Sshd, name = "box") {
  await nav(page, "Hosts");
  await page.getByRole("button", { name: "New host" }).first().click();
  const f = inspector(page);
  await f.getByLabel("Address").fill("127.0.0.1");
  await f.getByLabel("Port", { exact: true }).fill(String(sshd.port));
  await f.getByLabel("Name", { exact: true }).fill(name);
  await f.getByLabel("Username", { exact: true }).fill(sshd.user);
  if ((await f.getByLabel("Key", { exact: true }).locator("option").count()) < 3) {
    await f.getByLabel("Key", { exact: true }).selectOption("new");
    await dialog(page).getByRole("radio", { name: "Import" }).click();
    await dialog(page).getByLabel("Name").fill("test key");
    await dialog(page).getByLabel("Private key").fill(sshd.privateKey);
    await dialog(page).getByRole("button", { name: "Import" }).click();
    await expect(dialog(page)).toHaveCount(0);
  } else await f.getByLabel("Key", { exact: true }).selectOption({ label: "test key" });
}
export async function open(page: Page, sshd: Sshd) {
  await addHost(page, sshd);
  await page.getByRole("button", { name: "Save and connect" }).click();
  await page.getByRole("button", { name: "Trust and connect" }).click();
  await shows(page, prompt);
}
