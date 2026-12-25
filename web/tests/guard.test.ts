// Really installs things on the throwaway server of scripts/test-hub.sh; GUARD_PORT and GUARD_KEY point to it.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./world";

const port = Number(process.env.GUARD_PORT ?? 0);
const look = process.env.LOOK;

test("a server is looked at, locked better and connected to Wazuh", async ({ page, hub }) => {
  test.skip(!port, "needs the server of scripts/test-hub.sh");
  test.setTimeout(400_000);
  page.setDefaultTimeout(15_000);
  const wrong: string[] = [];
  page.on("pageerror", (e) => wrong.push(String(e)));
  const shot = async (name: string) => {
    if (!look) return;
    mkdirSync(look, { recursive: true });
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(look, name + ".png"), fullPage: true });
  };
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(hub.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await page.evaluate(async ({ port, key }) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text: key });
    const id = await core.create("key", { label: "Laptop", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    await core.create("host", { label: "shop", address: "127.0.0.1", port, username: "root", key_id: id, icon: "debian" } as never);
  }, { port, key: readFileSync(process.env.GUARD_KEY!, "utf8") });
  await page.getByRole("button", { name: "Connect to shop" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Dashboard" }).click();
  await page.getByRole("button", { name: "Trust and connect" }).click();
  await page.getByRole("status").getByText("Live", { exact: true }).waitFor();
  await page.getByRole("tab", { name: "Security", exact: true }).click();

  const verdict = page.locator(".verdict");
  await expect(verdict).toContainText("to look at");
  await expect(page.getByText("Passwords are accepted over SSH")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Who can get in" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Wazuh" })).toBeVisible();
  await shot("guard-1-before");

  // fail2ban, from the system's own packages. It is there already when the server was used before.
  if (await page.getByText("Nothing blocks addresses that guess passwords").isVisible()) {
    await page.getByRole("button", { name: "Install fail2ban" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Install" }).click();
  }
  await expect(page.getByText("fail2ban blocks addresses that guess passwords")).toBeVisible({ timeout: 180_000 });

  await page.getByLabel("Block an address").fill("203.0.113.7");
  await page.getByRole("button", { name: "Block", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Block" }).click();
  const row = page.getByRole("row", { name: /203\.0\.113\.7/ });
  await expect(row).toBeVisible({ timeout: 30_000 });
  await row.getByRole("button", { name: "Let in" }).click();
  await expect(row).toBeHidden({ timeout: 30_000 });

  // The Wazuh agent, pointed at a Wazuh server that is not there.
  await page.getByRole("button", { name: "Connect to Wazuh…" }).click();
  const dialog = page.getByRole("dialog", { name: "Connect this server to Wazuh" });
  await dialog.getByLabel("Your Wazuh server").fill("https://nowhere");
  await expect(dialog.getByRole("button", { name: "Install the agent" })).toBeDisabled();
  await dialog.getByLabel("Your Wazuh server").fill("127.0.0.1");
  await shot("guard-2-wazuh-dialog");
  await dialog.getByRole("button", { name: "Install the agent" }).click();
  const wazuh = page.locator("section", { has: page.getByRole("heading", { name: "Wazuh" }) });
  await expect(wazuh.getByText("Reports to")).toBeVisible({ timeout: 240_000 });
  await expect(wazuh).toContainText("127.0.0.1");
  await expect(wazuh.locator(".chip")).toHaveText(/Waiting for the Wazuh server|Cannot reach the Wazuh server/);
  await shot("guard-3-after");
  await page.setViewportSize({ width: 393, height: 760 });
  await shot("guard-4-phone");
  await page.setViewportSize({ width: 1440, height: 900 });
  await wazuh.getByRole("button", { name: "Remove…" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  await expect(wazuh.locator(".chip")).toHaveText("Not connected", { timeout: 120_000 });
  expect(wrong).toEqual([]);
});
