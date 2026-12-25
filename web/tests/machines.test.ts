// Private access as the page shows it: with made-up machines, and with the real ones of scripts/test-link.sh.
import type { Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./world";

const look = process.env.LOOK;
const shot = async (page: Page, name: string) => {
  if (!look) return;
  mkdirSync(look, { recursive: true });
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(look, `machines-${name}.png`) });
};
const open = async (page: Page) => {
  await page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name: "Machines", exact: true }).click();
  await page.getByRole("heading", { name: "Machines", level: 1 }).waitFor();
};

test("adds, approves, opens and removes machines", async ({ page, hub }) => {
  const wrong: string[] = [];
  page.on("pageerror", (e) => wrong.push(String(e)));
  page.setDefaultTimeout(6000);
  await page.goto(hub.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await page.evaluate(async () => {
    const core = window.testing.core as any;
    const server = await core.create("host", { label: "Cloud", address: "203.0.113.7", username: "root", icon: "ubuntu" });
    await core.create("host", { label: "Home PC", address: "192.168.1.20", username: "ann", icon: "windows" });
    const now = Date.now() / 1000;
    const all = { problem: null, ready: true, outdated: false, machines: [] as any[], asking: [] as any[] };
    const did: string[] = [];
    (window as any).fake = { all, did };
    const add = async (name: string, port: number, system: string, online: boolean) => {
      all.machines.push({ id: String(port).padStart(16, "0"), name, system, user: "ann", port, added: now, online, since: online ? now - 7200 : null, seen: online ? now : now - 86400 });
      return core.create("host", { label: name, address: "127.0.0.1", port, jump_host_ids: [server], icon: system.startsWith("Win") ? "windows" : "debian" });
    };
    core.inspect = async (host: string) => ({
      id: 1, close: async () => {}, machines: async () => structuredClone(all),
      linkMachine: async () => (did.push("link"), add("Home PC (anywhere)", 20001, "Windows 11 Pro", true)),
      inviteMachine: async () => {
        did.push(`invite ${host === server}`);
        setTimeout(() => all.asking.push({ id: "00000000000000aa", code: "kX3v 9QpL", offer: { name: "nas", system: "Debian GNU/Linux 13", user: "root", sshd: 22, key: "", host_keys: [] } }), 500);
        return { id: "00000000000000aa", unix: "sudo sh <<'KEYMOOR'\n…\nKEYMOOR\n", windows: "& {\n…\n}\n" };
      },
      approveMachine: async (a: any) => (did.push(`approve ${a.code}`), (all.asking.length = 0), add(a.offer.name, 20002, a.offer.system, false)),
      endInvitation: async () => did.push("refuse"),
      dropMachine: async (m: any) => {
        did.push(`drop ${m.name}`);
        all.machines.splice(all.machines.findIndex((x) => x.port === m.port), 1);
        for (const h of await core.list("host")) if (h.value.port === m.port) await core.remove(h.id);
      },
      closeMachines: async () => did.push("close"),
    });
  });

  await open(page);
  await shot(page, "empty");
  await page.getByRole("button", { name: "Add a machine" }).click();
  await expect(page.getByRole("button", { name: "Add", exact: true })).toBeDisabled();
  await page.getByLabel("Machine", { exact: true }).selectOption({ label: "Home PC" });
  await page.getByLabel("Reach it through").selectOption({ label: "Cloud" });
  await shot(page, "add");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const pc = page.getByRole("listitem").filter({ hasText: "Home PC (anywhere)" });
  await expect(pc).toContainText("Online, connected 2 hours ago");
  await expect(page.getByText("1 online")).toBeVisible();

  await page.getByRole("button", { name: "Add a machine" }).click();
  await page.getByLabel("Machine", { exact: true }).selectOption("other");
  await page.getByRole("button", { name: "Get the script" }).click();
  await expect(page.getByText("sudo sh <<'KEYMOOR'")).toBeVisible();
  await page.getByLabel("It runs").selectOption("windows");
  await expect(page.getByText("OpenSSH Server")).toBeVisible();
  const asks = page.getByRole("dialog").getByRole("region", { name: "nas asks to be let in" });
  await expect(asks).toContainText("kX3v 9QpL");
  await shot(page, "asks");
  await asks.getByRole("button", { name: "Approve" }).click();
  await page.getByRole("button", { name: "Close", exact: true }).last().click();
  const nas = page.getByRole("listitem").filter({ hasText: "nas" });
  await expect(nas).toContainText("Offline, last seen");
  await shot(page, "list");
  await page.setViewportSize({ width: 390, height: 780 });
  await shot(page, "phone");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.setViewportSize({ width: 1280, height: 720 });

  await page.getByRole("button", { name: "More for nas" }).click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(nas).toHaveCount(0);
  await page.getByRole("button", { name: "More for Cloud" }).click();
  await page.getByRole("menuitem", { name: "End private access" }).click();
  await page.getByRole("button", { name: "End", exact: true }).click();
  await expect(page.getByText("Reach your machines from anywhere")).toBeVisible();
  expect(await page.evaluate(() => (window as any).fake.did)).toEqual(["link", "invite true", "approve kX3v 9QpL", "drop nas", "drop Home PC (anywhere)", "close"]);
  expect(wrong).toEqual([]);
});

const real = process.env.LINK_KEY;
test("reaches a real machine that calls a real server", async ({ page, hub }) => {
  test.skip(!real, "needs scripts/test-link.sh keep");
  test.setTimeout(120_000);
  page.setDefaultTimeout(20_000);
  await page.goto(hub.signIn);
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await page.evaluate(async (text) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text });
    const key_id = await core.create("key", { label: "Test", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    await core.create("host", { label: "Cloud", address: "127.0.0.1", port: 2299, username: "root", key_id } as never);
    await core.create("host", { label: "Home PC", address: "127.0.0.1", port: 2298, username: "root", key_id } as never);
  }, readFileSync(real!, "utf8"));
  await open(page);
  await page.getByRole("button", { name: "Add a machine" }).click();
  await page.getByLabel("Machine", { exact: true }).selectOption({ label: "Home PC" });
  await page.getByLabel("Reach it through").selectOption({ label: "Cloud" });
  await page.getByRole("button", { name: "Add", exact: true }).click();
  for (let i = 0; i < 2; i++) await page.getByRole("button", { name: "Trust and connect" }).click();
  const pc = page.getByRole("listitem").filter({ hasText: "Home PC (anywhere)" });
  await expect(pc).toContainText("Online", { timeout: 30_000 });

  execFileSync("docker", ["restart", "-t", "2", "link-test-home"]);
  await expect(pc).toContainText("Offline", { timeout: 60_000 });
  await expect(pc).toContainText("Online", { timeout: 60_000 });
  await shot(page, "real");

  await page.getByRole("button", { name: "Connect to Home PC (anywhere)" }).click();
  await page.locator(".xterm-helper-textarea, textarea").first().waitFor({ state: "attached" });
  await page.waitForTimeout(2500);
  await page.keyboard.type("hostname > /tmp/reached\n");
  await expect.poll(() => { try { return execFileSync("docker", ["exec", "link-test-home", "cat", "/tmp/reached"], { stdio: "pipe" }).toString().trim(); } catch { return ""; } }, { timeout: 15_000 }).toBe("home-pc");
  await shot(page, "terminal");

  await open(page);
  await page.getByRole("button", { name: "More for Cloud" }).click();
  await page.getByRole("menuitem", { name: "End private access" }).click();
  await page.getByRole("button", { name: "End", exact: true }).click();
  await expect(page.getByText("Reach your machines from anywhere")).toBeVisible({ timeout: 30_000 });
  expect(execFileSync("docker", ["exec", "link-test-server", "sh", "-c", "ls -d /var/lib/keymoor-link 2>/dev/null; true"]).toString()).toBe("");
});
