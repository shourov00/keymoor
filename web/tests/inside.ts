import type { Page } from "@playwright/test";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, Hub, test as base } from "./world";

export const root = resolve(import.meta.dirname, "../..");
const program = process.env.APP_PROGRAM ?? join(root, "core/target/debug/examples/app");

/** With a hub that is part of an app, and the page as this app shows it. */
export const test = base.extend<{ app: Page }, { inside: Hub }>({
  userAgent: "Mozilla/5.0 Chrome/140.0 KodescapeShell/linux",
  inside: [
    async ({}, use) => {
      test.skip(!existsSync(program), "needs `cargo build -p hub --features here --example app`");
      const h = await Hub.start({}, program);
      await use(h);
      await h.stop();
    },
    { scope: "worker" },
  ],
  app: async ({ page, inside }, use) => {
    const wrong: string[] = [];
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.setDefaultTimeout(8000);
    await page.goto(inside.signIn);
    await page.getByRole("button", { name: "Continue without a password" }).click();
    await page.getByText("Add your first server").waitFor();
    await use(page);
    expect(wrong).toEqual([]);
  },
});
