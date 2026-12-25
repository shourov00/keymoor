// Pictures of every screen at the sizes of a Mac, an iPad and an iPhone. Runs only when LOOK names a folder.
import { devices, type Browser, type Page } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test, type Hub, type Sshd } from "./world";

const out = process.env.LOOK!;
const scale = Number(process.env.LOOK_SCALE ?? 1);
test.skip(!out, "LOOK is not set");
test.setTimeout(50_000);

const sizes = {
  mac: { viewport: { width: 1440, height: 900 } },
  ipad: { viewport: { width: 1180, height: 820 }, hasTouch: true, isMobile: true, userAgent: devices["iPad Pro 11"].userAgent },
  phone: { viewport: { width: 393, height: 760 }, hasTouch: true, isMobile: true, userAgent: devices["iPhone 15"].userAgent },
};
async function world(browser: Browser, hub: Hub, sshd: Sshd, size: keyof typeof sizes, light: boolean) {
  const context = await browser.newContext({ ...sizes[size], deviceScaleFactor: scale, colorScheme: light ? "light" : "dark" });
  const page = await context.newPage();
  page.setDefaultTimeout(6000);
  page.on("pageerror", (e) => console.log(size, String(e)));
  page.on("console", (m) => ["error", "warning"].includes(m.type()) && console.log(size, m.text()));
  const name = (n: string) => join(out, `${size}-${light ? "light" : "dark"}-${n}.png`);
  const shot = async (n: string) => { await page.waitForTimeout(350); await page.screenshot({ path: name(n) }); };
  await page.goto(hub.signIn);
  await page.getByRole("heading", { name: /Welcome/ }).waitFor();
  await shot("0-welcome");
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await shot("1-empty");
  // Filled through the app's own vault, as an import would.
  await page.evaluate(async ({ port, user, key }) => {
    const core = window.testing.core;
    const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("inspect_key", { text: key });
    const id = await core.create("key", { label: "Laptop", algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "vault" } as never);
    const prod = await core.create("group", { label: "Production", color_tag: "#EF7681" });
    const home = await core.create("group", { label: "Home lab" });
    const at = { address: "127.0.0.1", port, username: user, key_id: id };
    const list: [string, object][] = [
      ["web-1", { ...at, icon: "ubuntu", tags: ["web", "eu"], favorite: true }], ["web-2", { address: "10.0.4.12", username: "deploy", icon: "ubuntu", tags: ["web", "eu"] }],
      ["db-primary", { address: "10.0.4.20", username: "postgres", icon: "debian", tags: ["db"] }], ["cache", { address: "10.0.4.31", username: "root", icon: "alpine", tags: ["db"] }],
      ["Build machine", { address: "ci.example.com", port: 2222, username: "builder", icon: "fedora", color_tag: "#B594EA", tags: ["ci"] }], ["Mail", { address: "mail.example.com", username: "admin", icon: "freebsd" }],
      ["api-eu", { address: "10.0.5.2", username: "deploy", icon: "arch", group_id: prod }], ["nas", { address: "192.168.1.10", username: "me", icon: "linux", group_id: home }],
    ];
    for (const [label, h] of list) await core.create("host", { label, ...h } as never);
    const s = { folder_id: null, target_host_ids: [], paste_only: false, sort_order: 0 };
    await core.create("snippet", { ...s, label: "Disk usage", script: "df -h", tags: ["disk"] });
    await core.create("snippet", { ...s, label: "Restart a service", script: "sudo systemctl restart {{service:nginx}}", tags: ["systemd"] });
    await core.create("snippet", { ...s, label: "Follow the system log", script: "journalctl -f -n 100", tags: ["logs"] });
  }, { port: sshd.port, user: sshd.user, key: sshd.privateKey });
  await page.getByRole("button", { name: "Connect to web-1", exact: true }).first().waitFor();
  return { page, shot, context };
}
const go = async (page: Page, name: string, phone: boolean) => {
  const nav = page.getByRole("navigation", { name: "Sections" });
  if (phone && ["Snippets", "Keys", "Logs", "Settings"].includes(name)) {
    await nav.getByRole("button", { name: "More" }).click();
    await page.getByRole("menuitem", { name }).click();
  } else await nav.getByRole("button", { name, exact: true }).click();
};
for (const size of Object.keys(sizes) as (keyof typeof sizes)[])
  for (const light of [false, true])
    test(`${size} ${light ? "light" : "dark"}`, async ({ browser, hub, sshd }) => {
      mkdirSync(out, { recursive: true });
      const phone = size === "phone";
      const { page, shot, context } = await world(browser, hub, sshd, size, light);
      await shot("2-hosts");
      await page.getByRole("button", { name: "New host" }).click();
      await shot("3-editor");
      await page.getByRole("button", { name: "Show more" }).click();
      await shot("3-editor-more");
      await page.getByRole("complementary").getByRole("button", { name: "Close" }).click();
      await page.getByRole("button", { name: "Connect to web-1", exact: true }).first().click();
      await shot("4-asks");
      await page.getByRole("button", { name: /Trust/ }).click();
      await page.getByRole("tab", { name: /web-1/ }).waitFor();
      await page.waitForTimeout(1200);
      await page.keyboard.type(`cd ${sshd.files}; printf '\\033[32mok\\033[0m  nginx \\033[31merror\\033[0m 3\\n'; uname -a; ls -la /etc | head -20\r`);
      await page.waitForTimeout(500);
      await shot("5-terminal");
      if (!phone) {
        for (let i = 0; i < 3; i++) {
          await go(page, "Hosts", phone);
          await page.getByRole("button", { name: "Connect to web-1", exact: true }).first().click();
        }
        await page.waitForTimeout(1200);
        await shot("6-tabs");
        await page.getByRole("button", { name: "Split right" }).first().click();
        await page.waitForTimeout(1200);
        await shot("6-split");
        await page.keyboard.press("Control+Shift+K");
        await page.keyboard.type("re");
        await shot("7-palette");
        await page.keyboard.press("Escape");
      }
      writeFileSync(join(sshd.files, "deploy.sh"), "#!/bin/bash\n# Puts a new version online\nset -e\nfor host in web-1 web-2; do\n  rsync -a dist/ \"$host:/srv/app\"\n  ssh $host 'sudo systemctl reload nginx'\ndone\necho \"Done\"\n");
      writeFileSync(join(sshd.files, "notes.md"), "# Notes\n");
      mkdirSync(join(sshd.files, "releases"), { recursive: true });
      if (phone) await page.getByRole("button", { name: "Hosts", exact: true }).click();
      await go(page, "SFTP", phone);
      await shot("8-files-choose");
      await page.locator(".choose").getByRole("button", { name: /web-1/ }).click();
      await page.getByRole("button", { name: "Type a path" }).click();
      await page.getByRole("textbox", { name: "Path" }).fill(sshd.files);
      await page.keyboard.press("Enter");
      await page.getByText("deploy.sh").waitFor();
      await shot("9-files");
      if (phone || size === "ipad") await page.getByText("deploy.sh").tap();
      else await page.getByText("deploy.sh").dblclick();
      await page.locator(".cm-content").waitFor();
      await shot("10-editor");
      await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();
      for (const [i, s] of ["Snippets", "Keys", "Logs", "Settings"].entries()) {
        await go(page, s, phone);
        await shot(`${11 + i}-${s.toLowerCase()}`);
      }
      await page.getByRole("heading", { name: "Security check" }).first().scrollIntoViewIfNeeded();
      await shot("15-security");
      await context.close();
    });
