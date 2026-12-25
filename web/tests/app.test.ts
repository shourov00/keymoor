import { devices, type Page } from "@playwright/test";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test as base, type Hub, type Sshd } from "./world";

const test = base.extend<{ app: Page }>({
  app: async ({ page, hub }, use) => {
    const wrong: string[] = [];
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.on("console", (m) => m.type() === "error" && !/401/.test(m.text()) && wrong.push(m.text()));
    page.setDefaultTimeout(8000);
    await page.goto(hub.signIn);
    await page.getByRole("button", { name: "Continue without a password" }).click();
    await page.getByText("Add your first server").waitFor();
    await use(page);
    expect(wrong).toEqual([]);
  },
});
const nav = (page: Page, name: string) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name, exact: true }).click();
const dialog = (page: Page) => page.getByRole("dialog");
const inspector = (page: Page) => page.getByRole("complementary");
const screen = (page: Page, i = 0) =>
  page.evaluate((i) => {
    const b = window.testing.sessions()[i]?.term.buffer.active;
    return b ? Array.from({ length: b.length }, (_, y) => b.getLine(y)!.translateToString(true)).join("\n").trimEnd() : "";
  }, i);
const shows = (page: Page, text: string | RegExp, i = 0) => expect.poll(() => screen(page, i)).toMatch(text);
const mac = process.platform === "darwin";
const prompt = /[#$%] ?$/;

async function addHost(page: Page, sshd: Sshd, name = "box") {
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
async function open(page: Page, sshd: Sshd) {
  await addHost(page, sshd);
  await page.getByRole("button", { name: "Save and connect" }).click();
  await page.getByRole("button", { name: "Trust and connect" }).click();
  await shows(page, prompt);
}

test("a host is made, used, changed and deleted", async ({ app, sshd }) => {
  await open(app, sshd);
  await app.keyboard.type("echo $((6*7))-ok\n");
  await shows(app, "42-ok");
  // The shell tells its folder, and the tab shows it.
  await app.keyboard.type("cd /usr/lib\n");
  await expect(app.getByRole("tab", { name: /box/ })).toContainText("lib");
  await app.keyboard.type("exit 3\n");
  await app.getByText("Ended with code 3.").waitFor();
  await app.getByRole("button", { name: "Connect again" }).click();
  await shows(app, /42-ok[\s\S]*exit 3[\s\S]*[#$%] ?$/);
  // Without a problem, the pane simply goes.
  await app.keyboard.type("exit\n");
  await expect(app.getByRole("tab")).toHaveCount(0);

  await nav(app, "Hosts");
  await app.getByRole("button", { name: "Edit box" }).click();
  await inspector(app).getByLabel("Name", { exact: true }).fill("renamed");
  await expect(inspector(app).getByLabel("Tags")).toHaveCount(0);
  await inspector(app).getByRole("button", { name: "Show more" }).click();
  await inspector(app).getByLabel("Tags").fill("web,");
  await inspector(app).getByRole("button", { name: "Close" }).click();
  await dialog(app).getByRole("button", { name: "Cancel" }).click();
  await inspector(app).getByRole("button", { name: "Save", exact: true }).click();
  await app.getByRole("button", { name: "Connect to renamed" }).waitFor();
  await app.getByRole("button", { name: "web", exact: true }).click();
  await expect(app.getByRole("button", { name: "Connect to renamed" })).toBeVisible();
  await app.getByRole("button", { name: "Connect to renamed" }).click({ button: "right" });
  await app.getByRole("menuitem", { name: "Delete" }).click();
  await dialog(app).getByRole("button", { name: "Delete" }).click();
  await app.getByText("Add your first server").waitFor();
});

test("an address in the search field connects at once", async ({ app, sshd }) => {
  await app.getByPlaceholder("Find a host").fill(`${sshd.user}@127.0.0.1:${sshd.port}`);
  await app.keyboard.press("Enter");
  await app.getByRole("button", { name: "Trust and connect" }).click();
  // This server takes keys only, so it says no in words.
  await app.getByText(/Could not connect/).waitFor();
  await app.getByRole("button", { name: "Edit host" }).click();
  await expect(inspector(app).getByLabel("Address")).toHaveValue("127.0.0.1");
});

test.describe("with an Android keyboard", () => {
  test.use({ userAgent: devices["Pixel 7"].userAgent });
  test("fast typing and corrected words arrive once", async ({ app, sshd }) => {
    await open(app, sshd);
    // What such a keyboard does: no key is named, and the text of the field changes, here faster than the page draws.
    const becomes = (...texts: string[]) => app.evaluate((texts) => {
      const field = window.testing.sessions()[0]!.term.textarea!;
      field.focus();
      field.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
      for (const text of texts) {
        field.dispatchEvent(new KeyboardEvent("keydown", { keyCode: 229, key: "Unidentified", bubbles: true }));
        field.value = text;
        field.dispatchEvent(new CompositionEvent("compositionupdate", { data: text, bubbles: true }));
        field.dispatchEvent(new InputEvent("input", { inputType: "insertCompositionText", data: text, bubbles: true }));
      }
      field.dispatchEvent(new CompositionEvent("compositionend", { data: texts.at(-1), bubbles: true }));
    }, texts);
    await becomes("e", "ec", "ech", "echo", "echo ", "echo o", "echo on", "echo ont", "echo one", "echo one-", "echo one-t", "echo one-tw");
    await becomes("echo one-two", "echo one-two\n");
    await shows(app, /^one-two$/m);
    await becomes("echo thre");
    await becomes("echo three");
    await becomes("echo the");
    await app.keyboard.press("Enter");
    await shows(app, /^the$/m);
  });
});

test("panes, typing in all of them, tabs after a reload", async ({ app, sshd }) => {
  await open(app, sshd);
  await app.keyboard.type("cd /usr\n");
  await expect(app.getByRole("tab", { name: /box/ })).toContainText("usr");
  await app.keyboard.press(mac ? "Meta+d" : "Control+Shift+D");
  await shows(app, prompt, 1);
  await app.keyboard.type("pwd\n");
  await shows(app, "/usr\n", 1);
  await app.keyboard.press(mac ? "Meta+Shift+d" : "Control+Shift+E");
  await shows(app, prompt, 2);
  await app.getByRole("button", { name: "More" }).last().click();
  await app.getByRole("menuitem", { name: "Type in all panes" }).click();
  await app.waitForTimeout(100);
  await app.evaluate(() => window.testing.sessions()[2].focus());
  await app.keyboard.type("echo all-$((1+1))\n");
  for (const i of [0, 1, 2]) await shows(app, "all-2", i);
  const divider = app.getByRole("separator").first();
  const box = (await divider.boundingBox())!;
  const wide = () => app.evaluate(() => window.testing.sessions()[0].term.cols);
  const before = await wide();
  await app.mouse.move(box.x + 4, box.y + 200);
  await app.mouse.down();
  await app.mouse.move(box.x + 204, box.y + 200, { steps: 4 });
  await app.mouse.up();
  await expect.poll(wide).toBeGreaterThan(before + 15);
  const colours = () => app.locator(".panehead").evaluateAll((all) => all.map((e) => (e as HTMLElement).style.getPropertyValue("--tab")));
  expect(new Set(await colours()).size).toBe(3);
  await app.getByRole("tab", { name: /box/ }).click({ button: "right" });
  await app.getByRole("menuitem", { name: "Colour" }).click();
  await app.getByRole("menuitem", { name: "Red" }).click();
  const red = () => expect(app.getByRole("tab").first()).toHaveAttribute("style", /#EF7681/i);
  await red();
  await app.getByRole("button", { name: "More" }).last().click();
  await app.getByRole("menuitem", { name: /workspace/ }).click();
  await dialog(app).getByLabel("Name").fill("Three");
  await dialog(app).getByRole("button", { name: "Save" }).click();
  await expect(dialog(app)).toHaveCount(0);

  await app.reload();
  for (const i of [0, 1, 2]) await shows(app, prompt, i);
  await red();
  await app.getByRole("tab", { name: /Three/ }).getByRole("button", { name: /^Close/ }).click();
  await nav(app, "Hosts");
  await app.getByRole("button", { name: /Three/ }).first().click();
  for (const i of [0, 1, 2]) await shows(app, prompt, i);
  // Numbers grow with every start of a program, so each pane is a shell of its own.
  expect(await app.evaluate(() => window.testing.sessions().length)).toBe(3);
});

test("suggestions, history and search in the terminal", async ({ app, sshd }) => {
  await open(app, sshd);
  await app.keyboard.type("echo first-command\n");
  await shows(app, /first-command\n.*[#$%] ?$/);
  await app.keyboard.type("echo fi", { delay: 30 });
  const list = app.getByRole("listbox", { name: "Suggestions" });
  await list.getByText("echo first-command").waitFor();
  await app.keyboard.press("ArrowDown");
  await app.keyboard.press("Enter");
  await expect(list).toHaveCount(0);
  await shows(app, /[#$%] echo first-command$/);
  await app.keyboard.press("Enter");
  await app.keyboard.press(mac ? "Meta+f" : "Control+Shift+F");
  await app.getByPlaceholder("Find", { exact: true }).fill("first");
  await app.getByText(/of 4/).waitFor();
  await app.keyboard.press("Escape");
  await nav(app, "Logs");
  await app.getByRole("radio", { name: "Command history" }).click();
  await app.getByText("echo first-command").waitFor();
  await app.getByRole("button", { name: "Save as snippet" }).first().click();
  await nav(app, "Snippets");
  await expect(app.getByRole("listitem")).toHaveCount(1);
});

test("snippets ask for their values and run on several hosts", async ({ app, sshd }) => {
  await addHost(app, sshd, "one");
  await app.getByRole("button", { name: "Save", exact: true }).click();
  await app.getByRole("button", { name: "Connect to one" }).waitFor();
  await addHost(app, sshd, "two");
  await app.getByRole("button", { name: "Save", exact: true }).click();
  await nav(app, "Snippets");
  await app.getByRole("button", { name: "New snippet" }).first().click();
  await inspector(app).getByLabel("Name").fill("Greet");
  await inspector(app).getByLabel("Script").fill("echo hello-{{who:you}} | tr a-z A-Z");
  await inspector(app).getByText("Asks for: who (you)").waitFor();
  await inspector(app).getByRole("button", { name: "Save", exact: true }).click();
  await app.getByRole("button", { name: "Run" }).click();
  await dialog(app).getByLabel("who").fill("team");
  await dialog(app).getByRole("button", { name: "Choose hosts" }).click();
  await dialog(app).getByRole("button", { name: "All" }).click();
  await dialog(app).getByRole("button", { name: "Choose (2)" }).click();
  await expect(dialog(app).getByLabel("who")).toHaveValue("team");
  await dialog(app).getByRole("button", { name: "Run" }).click();
  await app.getByRole("button", { name: "Trust and connect" }).first().click();
  // The second host is the same server: asked again only if it was already asking.
  await app.getByRole("button", { name: "Trust and connect" }).click({ timeout: 1500 }).catch(() => {});
  await app.getByText("2 of 2 succeeded").waitFor();
  await expect(app.getByText(/HELLO-TEAM/)).toHaveCount(2);
});

test("files: up, down, edit, rename, permissions, delete", async ({ app, sshd }) => {
  const dir = join(sshd.files, "ui");
  mkdirSync(join(dir, "folder"), { recursive: true });
  writeFileSync(join(dir, "a.txt"), "alpha\n");
  await addHost(app, sshd);
  await inspector(app).getByRole("button", { name: "Show more" }).click();
  await inspector(app).getByText("When connected").click();
  await inspector(app).getByLabel("Folder for files").fill(dir);
  await app.getByRole("button", { name: "Save", exact: true }).click();
  await app.getByRole("button", { name: "More for box" }).click();
  await app.getByRole("menuitem", { name: "Files" }).click();
  await app.getByRole("button", { name: "Trust and connect" }).click();
  const row = (name: string) => app.getByRole("row", { name: new RegExp("^" + name.replace(".", "\\.")) });
  await row("a.txt").waitFor();

  await row("a.txt").dblclick();
  await app.locator(".cm-content").click();
  await app.keyboard.press(mac ? "Meta+ArrowDown" : "Control+End");
  await app.keyboard.type("beta");
  await app.keyboard.press("ControlOrMeta+s");
  await app.getByText("Saved", { exact: true }).waitFor();
  expect(readFileSync(join(dir, "a.txt"), "utf8")).toBe("alpha\nbeta");
  // Changed by somebody else meanwhile: asked before it is replaced.
  await app.waitForTimeout(1100);
  writeFileSync(join(dir, "a.txt"), "other");
  await app.locator(".cm-content").click();
  await app.keyboard.type("!");
  await app.getByRole("button", { name: "Save", exact: true }).click();
  await app.getByText("The file has changed on the server").waitFor();
  await dialog(app).last().getByRole("button", { name: "Cancel" }).click();
  expect(readFileSync(join(dir, "a.txt"), "utf8")).toBe("other");
  await dialog(app).getByRole("button", { name: "Close" }).click();
  await dialog(app).last().getByRole("button", { name: "Discard" }).click();

  const chooser = app.waitForEvent("filechooser");
  await app.getByRole("button", { name: "Add" }).click();
  await app.getByRole("menuitem", { name: "Upload files" }).click();
  await (await chooser).setFiles([{ name: "up.bin", mimeType: "application/octet-stream", buffer: Buffer.alloc(3_000_000, 7) }, { name: "up2.txt", mimeType: "text/plain", buffer: Buffer.from("two") }]);
  await row("up2.txt").waitFor();
  await row("up.bin").waitFor();
  await expect.poll(() => statSync(join(dir, "up.bin")).size).toBe(3_000_000);

  // The connection is lost, as after a sleep: made again when it is needed.
  sshd.dropConnections();
  const again = app.waitForEvent("filechooser");
  await app.getByRole("button", { name: "Add" }).click();
  await app.getByRole("menuitem", { name: "Upload files" }).click();
  await (await again).setFiles([{ name: "after.txt", mimeType: "text/plain", buffer: Buffer.from("after") }]);
  await row("after.txt").waitFor();
  await expect.poll(() => readFileSync(join(dir, "after.txt"), "utf8")).toBe("after");
  sshd.dropConnections();
  await row("folder").dblclick();
  await app.getByText("This folder is empty").waitFor();
  await app.getByRole("button", { name: "Up", exact: true }).click();
  await row("after.txt").click();
  await app.keyboard.press(mac ? "Meta+Backspace" : "Delete");
  await dialog(app).getByRole("button", { name: "Delete" }).click();
  await expect(row("after.txt")).toHaveCount(0);

  await row("a.txt").click();
  await row("up2.txt").click({ modifiers: ["Shift"] });
  await app.getByText(/3 chosen/).waitFor();
  await row("up2.txt").click();
  const download = app.waitForEvent("download");
  await app.getByRole("button", { name: "Download" }).click();
  expect(readFileSync(await (await download).path(), "utf8")).toBe("two");

  // Into the folder with the mouse, then there by the keyboard.
  await row("up2.txt").dragTo(row("folder"));
  await expect.poll(() => existsSync(join(dir, "folder/up2.txt"))).toBe(true);
  await expect(row("up2.txt")).toHaveCount(0);

  await row("a.txt").click({ button: "right" });
  await app.getByRole("menuitem", { name: "Rename" }).click();
  await dialog(app).getByLabel("New name").fill("b.txt");
  await dialog(app).getByRole("button", { name: "Rename" }).click();
  await row("b.txt").waitFor();
  await row("b.txt").click({ button: "right" });
  await app.getByRole("menuitem", { name: "Permissions" }).click();
  await dialog(app).getByLabel("As a number").fill("640");
  await dialog(app).getByRole("button", { name: "Apply" }).click();
  await expect.poll(() => statSync(join(dir, "b.txt")).mode & 0o777).toBe(0o640);
  await expect(dialog(app)).toHaveCount(0);
  await app.getByRole("grid").focus();
  await app.keyboard.press(mac ? "Meta+Backspace" : "Delete");
  await dialog(app).getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => existsSync(join(dir, "b.txt"))).toBe(false);
  expect(existsSync(join(dir, "up.bin"))).toBe(true);
});

test("the vault with a password: locks, opens, moves to another browser as a backup", async ({ page, browser, hub, sshd }) => {
  await page.goto(hub.signIn);
  await page.getByLabel("Vault password").fill("correct horse");
  await page.getByLabel("Repeat it").fill("correct horse");
  await page.getByRole("button", { name: "Create vault" }).click();
  await addHost(page, sshd);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page.getByRole("button", { name: "Connect to box" }).waitFor();
  await nav(page, "Settings");
  await page.getByRole("button", { name: "Back up" }).click();
  await dialog(page).getByLabel("Passphrase").fill("other phrase");
  const file = page.waitForEvent("download");
  await dialog(page).getByRole("button", { name: "Save file" }).click();
  const backup = readFileSync(await (await file).path());
  expect(backup.includes("127.0.0.1")).toBe(false);

  await page.getByRole("button", { name: "Lock" }).click();
  await page.getByLabel("Vault password").fill("wrong");
  await page.getByRole("button", { name: "Unlock" }).click();
  await page.locator(".hint.bad").waitFor();
  await expect(page.getByText("box")).toHaveCount(0);
  await page.getByLabel("Vault password").fill("correct horse");
  await page.keyboard.press("Enter");
  await nav(page, "Hosts");
  await page.getByRole("button", { name: "Connect to box" }).waitFor();

  const other = await (await browser.newContext()).newPage();
  await other.goto(hub.signIn);
  await other.getByRole("button", { name: "Continue without a password" }).click();
  await nav(other, "Settings");
  const chooser = other.waitForEvent("filechooser");
  await other.getByRole("button", { name: "Restore" }).click();
  await (await chooser).setFiles({ name: "x.backup", mimeType: "application/octet-stream", buffer: backup });
  await dialog(other).getByLabel("Passphrase").fill("other phrase");
  await dialog(other).getByRole("button", { name: "Restore" }).click();
  await nav(other, "Hosts");
  await other.getByRole("button", { name: "Connect to box" }).click();
  await other.getByRole("button", { name: "Trust and connect" }).click();
  await shows(other, prompt);
  await other.context().close();
});

test("import, themes, look and a log", async ({ app, sshd }) => {
  await app.getByRole("button", { name: "Import" }).click();
  await dialog(app).getByLabel("From").selectOption("csv");
  const chooser = app.waitForEvent("filechooser");
  await dialog(app).getByRole("button", { name: "Choose file" }).click();
  await (await chooser).setFiles({ name: "h.csv", mimeType: "text/csv", buffer: Buffer.from("name,address,username,group\nalpha,10.0.0.1,me,Lab\nbeta,10.0.0.2,me,Lab\n") });
  await dialog(app).getByText(/2 hosts/).waitFor();
  await dialog(app).getByRole("button", { name: "Import" }).click();
  await app.getByRole("button", { name: /Lab\s*2 hosts/ }).click();
  await app.getByRole("button", { name: "Connect to alpha" }).waitFor();
  await nav(app, "Settings");
  await app.getByRole("radio", { name: "Light" }).click();
  await expect(app.locator("html")).toHaveAttribute("data-look", "light");
  await app.getByRole("button", { name: /Theme/ }).click();
  await dialog(app).getByLabel("Search themes").fill("light");
  await dialog(app).getByRole("radio").first().click();
  await dialog(app).getByRole("button", { name: "Done" }).click();
  await app.reload();
  await expect(app.locator("html")).toHaveAttribute("data-look", "light");
  await open(app, sshd);
  await app.evaluate(() => window.testing.sessions()[0].focus());
  await app.keyboard.type("echo on-tape\n");
  await shows(app, /on-tape\n/);
  await app.getByRole("button", { name: "More" }).last().click();
  await app.getByRole("menuitem", { name: "Stop logging" }).click();
  await nav(app, "Logs");
  await app.getByPlaceholder("Search in logs").fill("on-tape");
  await app.getByRole("button", { name: "Log of box" }).click();
  await expect(dialog(app).locator(".xterm")).toBeVisible();
  await dialog(app).getByLabel("Comment").fill("the tape");
  await dialog(app).getByRole("button", { name: "Done" }).click();
  await app.getByText("the tape").waitFor();
  await app.getByRole("button", { name: "Bookmark" }).click();
  await app.getByRole("button", { name: "Remove bookmark" }).waitFor();
  await nav(app, "Settings");
  await app.getByText("Save session logs").click();
  await dialog(app).getByRole("button", { name: "Stop and delete logs" }).click();
  await nav(app, "Logs");
  await app.getByText("No logs yet").waitFor();
});

test("the security check finds what could be safer", async ({ app }) => {
  // The answer of haveibeenpwned.com, without asking it. A shared worker's requests cannot be answered here.
  const hash = createHash("sha1").update("one for all").digest("hex").toUpperCase();
  const asked: string[] = [];
  await app.route("https://api.pwnedpasswords.com/**", (r) => {
    asked.push(r.request().url());
    return r.fulfill({ body: `${"0".repeat(35)}:0\r\n${hash.slice(5)}:37`, headers: { "access-control-allow-origin": "*" } });
  });
  await app.addInitScript(() => Reflect.deleteProperty(window, "SharedWorker"));
  await app.reload();
  await nav(app, "Settings");
  await app.getByText("Nothing to improve was found").waitFor();
  await app.evaluate(async () => {
    const core = window.testing.core;
    const settings = { username: "me", password: "one for all" };
    await core.create("host", { label: "alpha", address: "192.0.2.1", ...settings } as never);
    await core.create("host", { label: "beta", address: "192.0.2.2", ...settings } as never);
  });
  await app.getByRole("button", { name: "Check for leaked passwords" }).click();
  await app.getByText("Leaked password", { exact: true }).click();
  await app.getByText("Seen 37 times in stolen data.").waitFor();
  expect(asked).toEqual([`https://api.pwnedpasswords.com/range/${hash.slice(0, 5)}`]);
  await app.getByText("Same password in several places").click();
  await app.getByRole("button", { name: "Open beta" }).first().click();
  await expect(inspector(app).getByLabel("Address")).toHaveValue("192.0.2.2");
});

test("a new browser needs the hub's key", async ({ page, hub }: { page: Page; hub: Hub }) => {
  await page.goto(hub.url);
  await page.getByLabel("Key or address").fill("nonsense");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByText("This key is not right.").waitFor();
  await page.getByLabel("Key or address").fill(hub.signIn);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByRole("heading", { name: /Welcome/ }).waitFor();
});
