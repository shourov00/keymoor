// Every screen at every width, with a mouse and by touch: nothing sticks out, nothing is cut off, and all text can be read.
import type { Browser, Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "./inside";
import { expect, type Hub } from "./world";
import { dialog, nav } from "./steps";

const look = process.env.LOOK;
const mouse = [[360, 640], [600, 800], [768, 1024], [900, 700], [1024, 768], [1280, 720], [1440, 900], [1920, 1080], [2560, 1440], [3840, 2160]];
const touch = [[320, 568], [360, 740], [393, 852], [430, 932], [844, 390], [768, 1024], [820, 1180], [1024, 1366], [1366, 1024]];

/** What is wrong on the screen as it is now. */
const check = (page: Page, byTouch: boolean) => page.evaluate((byTouch) => {
  const wrong = new Set<string>();
  const name = (e: Element) => `<${e.tagName.toLowerCase()} ${String(e.getAttribute("class") ?? "")}> “${(e.textContent || e.getAttribute("aria-label") || "").trim().slice(0, 40)}”`;
  const wide = document.documentElement.scrollWidth - innerWidth;
  if (wide > 0) wrong.add(`the page is ${wide} wider than the window`);
  const dialogs = document.querySelectorAll("dialog[open]");
  for (const e of (dialogs[dialogs.length - 1] ?? document.body).querySelectorAll<HTMLElement>("*")) {
    if (e.closest(".xterm, .cm-editor, .themepreview, .sr, svg, [inert]") || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const r = e.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) continue;
    const s = getComputedStyle(e);
    const own = [...e.childNodes].some((n) => n.nodeType === 3 && n.nodeValue!.trim());
    const control = e.matches("button, input, select, textarea");
    if (own || control) {
      const size = parseFloat(s.fontSize);
      if (size < 11) wrong.add(`${size} px is too small: ${name(e)}`);
      if (byTouch && e.matches("input:not([type=checkbox], [type=radio], [role=switch], [type=color], [type=file]), textarea, select") && size < 16) wrong.add(`${size} px makes an iPhone zoom in: ${name(e)}`);
      let scrolls = false;
      for (let p = e.parentElement; p; p = p.parentElement) if (/auto|scroll|hidden|clip/.test(getComputedStyle(p).overflowX) && p !== document.body && p !== document.documentElement) { scrolls = /auto|scroll/.test(getComputedStyle(p).overflowX) || p.scrollWidth <= p.clientWidth + 1; if (scrolls) break; }
      if (!scrolls && (r.right > innerWidth + 1 || r.left < -1)) wrong.add(`sticks out by ${Math.round(Math.max(r.right - innerWidth, -r.left))}: ${name(e)}`);
    }
    if (own && s.textOverflow !== "ellipsis" && s.webkitLineClamp === "none") {
      if (/hidden|clip/.test(s.overflowX) && e.scrollWidth > e.clientWidth + 1) wrong.add(`cut off sideways: ${name(e)}`);
      if (/hidden|clip/.test(s.overflowY) && e.scrollHeight > e.clientHeight + 2) wrong.add(`cut off below: ${name(e)}`);
    }
    if (e.matches("button") && own && s.whiteSpace === "nowrap" && e.scrollWidth > e.clientWidth + 1 && s.textOverflow !== "ellipsis") wrong.add(`text wider than its button: ${name(e)}`);
    if (e.matches("button") && e.scrollHeight > e.clientHeight + 3 && !/auto|scroll/.test(s.overflowY)) wrong.add(`text higher than its button: ${name(e)}`);
    if (byTouch && e.matches("button, select, [role=switch]") && !e.closest("p") && (r.height < 28 || r.width < 28)) wrong.add(`${Math.round(r.width)}×${Math.round(r.height)} is small for a finger: ${name(e)}`);
  }
  return [...wrong];
}, byTouch);

async function start(browser: Browser, hub: Hub, byTouch: boolean, sizes: number[][]) {
  const [width, height] = byTouch ? [1024, 1366] : [1440, 900];
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: byTouch, isMobile: byTouch, colorScheme: "dark", userAgent: `Mozilla/5.0 Chrome/140.0 Keymoor/${byTouch ? "android" : "linux"}` });
  const page = await context.newPage();
  page.setDefaultTimeout(6000);
  const found: string[] = [];
  const all = async (screen: string) => {
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await page.waitForTimeout(60);
      found.push(...(await check(page, byTouch)).map((w) => `${screen} ${width}×${height}: ${w}`));
      if (look) { mkdirSync(look, { recursive: true }); await page.waitForTimeout(150); await page.screenshot({ path: join(look, `${byTouch ? "touch" : "mouse"}-${screen}-${width}.png`) }); }
    }
    await page.setViewportSize({ width, height });
  };
  await page.goto(hub.signIn);
  await page.getByRole("heading", { name: /Welcome/ }).waitFor();
  await all("welcome");
  await page.getByRole("button", { name: "Continue without a password" }).click();
  await page.getByText("Add your first server").waitFor();
  await all("empty");
  await page.evaluate(async () => {
    const c = window.testing.core;
    const group = await c.create("group", { label: "Production in Frankfurt and Amsterdam", color_tag: "#EF7681" } as never);
    const made = await c.data<Record<string, string>>("generate_key", { key_type: "ed25519", text: "laptop" });
    await c.create("key", { label: "Laptop", algorithm: made.algorithm, public_key: made.public_key, private_key: made.private_key, storage: "vault" } as never);
    const names = ["web-1", "web-2", "a-server-with-quite-a-long-name-that-goes-on", "db-primary", "Mail"];
    const ids: string[] = [];
    for (const [i, label] of names.entries()) ids.push(await c.create("host", { label, address: i === 2 ? "a-very-long-subdomain.of.some.company.example.com" : `10.0.4.${i}`, port: 22 + i, username: "deploy", icon: "ubuntu", tags: ["web", "europe"], favorite: i === 0, group_id: i === 4 ? group : null } as never));
    const rule = { host_id: ids[0], bind_address: "127.0.0.1", auto_start: false };
    await c.create("port_rule", { ...rule, label: "Database", kind: "local", bind_port: 5432, target_host: "database.internal.example.com", target_port: 5432 } as never);
    await c.create("port_rule", { ...rule, label: "", kind: "dynamic", bind_port: 1080, target_host: "", target_port: 0 } as never);
    const s = { folder_id: null, target_host_ids: [], paste_only: false, sort_order: 0 };
    await c.create("snippet", { ...s, label: "Restart a service", script: "sudo systemctl restart {{service:nginx}} && journalctl -f -n 100 -u {{service:nginx}}", tags: ["systemd"] } as never);
  });
  await page.getByRole("button", { name: "Connect to web-1", exact: true }).first().waitFor();
  return { page, all, found, context };
}

for (const byTouch of [false, true])
  test(`every screen at every size, ${byTouch ? "by touch" : "with a mouse"}`, async ({ browser, inside }) => {
    test.setTimeout(90_000);
    const { page, all, found, context } = await start(browser, inside, byTouch, byTouch ? touch : mouse);
    await all("hosts");
    await page.getByRole("button", { name: "New host" }).click();
    await page.getByRole("button", { name: "Show more" }).click();
    await all("host-editor");
    await page.getByRole("complementary").getByRole("button", { name: "Close" }).click();
    for (const s of ["SFTP", "Forwarding", "Snippets", "Keys", "Logs", "Monitor", "Machines", "Settings"]) {
      await nav(page, s);
      await page.waitForTimeout(150);
      await all(s.toLowerCase());
    }
    await page.setViewportSize({ width: 844, height: 390 });
    await nav(page, "Settings").catch(() => found.push("844×390: Settings cannot be reached"));
    await page.getByRole("button", { name: "Export", exact: true }).click();
    await all("export");
    await dialog(page).getByRole("button", { name: "Cancel" }).click();
    await nav(page, "Forwarding");
    await page.getByRole("button", { name: "New rule" }).first().click();
    await all("rule");
    await dialog(page).getByRole("button", { name: "Cancel" }).click();
    // The text size a person set in the browser.
    await page.evaluate(() => { document.documentElement.style.fontSize = "24px"; });
    for (const s of ["Hosts", "Keys", "Settings", "Monitor", "SFTP"]) { await nav(page, s); await all(`large-text-${s.toLowerCase()}`); }
    await context.close();
    expect(found).toEqual([]);
  });
