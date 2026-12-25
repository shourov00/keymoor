// Real servers for the tests: an SSH server and the hub, on free ports, stopped afterwards.
import { test as base, expect, type Page } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, connect } from "node:net";
import { tmpdir, userInfo } from "node:os";
import { join, resolve } from "node:path";
import type { Session } from "../src/app/sessions";
import type { Client } from "../src/core/client";

export const freePort = () =>
  new Promise<number>((done) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address() as { port: number };
      s.close(() => done(port));
    });
  });
export async function until(what: string, check: () => boolean | Promise<boolean>, ms = 15000) {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 25))) if (await check()) return;
  throw new Error(`waited too long for ${what}`);
}
const answers = (port: number) =>
  new Promise<boolean>((done) => {
    const s = connect(port, "127.0.0.1", () => (s.destroy(), done(true)));
    s.on("error", () => done(false));
  });

export class Sshd {
  child!: ChildProcess;
  constructor(readonly dir: string, readonly port: number) {}
  user = userInfo().username;
  /** A folder of its own for the files the tests write. */
  get files() {
    return join(this.dir, "files");
  }
  get privateKey() {
    return readFileSync(join(this.dir, "id"), "utf8");
  }
  /** `more` goes into its configuration, once its folder exists. */
  static async start(more: (s: Sshd) => string = () => "") {
    const s = new Sshd(mkdtempSync(join(tmpdir(), "sshd-")), await freePort());
    const p = (n: string) => join(s.dir, n);
    for (const k of ["host", "id"]) execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "test key", "-f", p(k)]);
    copyFileSync(p("id.pub"), p("authorized"));
    if (process.platform === "linux") mkdirSync("/run/sshd", { recursive: true });
    mkdirSync(s.files);
    writeFileSync(
      p("config"),
      `ListenAddress 127.0.0.1\nPort ${s.port}\nHostKey ${p("host")}\nAuthorizedKeysFile ${p("authorized")}\nStrictModes no\nPidFile none\n` +
        "PasswordAuthentication no\nUsePAM no\nSubsystem sftp internal-sftp\nAcceptEnv LANG\nMaxStartups 100\nLogLevel ERROR\n" + more(s),
    );
    await s.launch();
    return s;
  }
  async launch() {
    this.child = spawn("/usr/sbin/sshd", ["-D", "-e", "-f", join(this.dir, "config")], { stdio: "ignore" });
    await until("sshd", () => answers(this.port));
  }
  dropConnections() {
    const below = (pid: number): number[] => {
      let out = "";
      try {
        out = execFileSync("pgrep", ["-P", String(pid)], { encoding: "utf8" });
      } catch {}
      return out.split("\n").filter(Boolean).map(Number).flatMap((c) => [c, ...below(c)]);
    };
    for (const pid of below(this.child.pid!)) {
      try {
        process.kill(pid, "SIGKILL");
      } catch {}
    }
  }
  stop() {
    this.dropConnections();
    this.child.kill();
    rmSync(this.dir, { recursive: true, force: true });
  }
}

export class Hub {
  child!: ChildProcess;
  log = "";
  signIn = "";
  constructor(readonly dir: string, readonly port: number, readonly env: Record<string, string>, readonly program = process.env.HUB_PROGRAM ?? resolve(import.meta.dirname, "../../core/target/debug/hub")) {}
  static async start(env: Record<string, string> = {}, program?: string) {
    const h = new Hub(mkdtempSync(join(tmpdir(), "hub-")), await freePort(), env, program);
    await h.launch();
    return h;
  }
  async launch() {
    this.child = spawn(this.program, {
      env: { PATH: process.env.PATH, HUB_LISTEN: `127.0.0.1:${this.port}`, HUB_DATA: this.dir, HUB_WEB: process.env.TEST_SITE, ...this.env },
    });
    for (const s of [this.child.stdout!, this.child.stderr!]) s.on("data", (d) => (this.log += d));
    await until("the hub", () => answers(this.port));
    await until("the address", () => /\/#key=\S+/.test(this.log));
    this.signIn = this.log.match(/http\S+#key=\S+/)![0];
  }
  get url() {
    return `http://127.0.0.1:${this.port}`;
  }
  async halt() {
    const gone = new Promise((r) => this.child.once("exit", r));
    this.child.kill();
    await gone;
  }
  async stop() {
    await this.halt();
    rmSync(this.dir, { recursive: true, force: true });
  }
}

declare global {
  interface Window {
    core: Client;
    testing: { core: Client; sessions: () => Session[] };
  }
}

export const test = base.extend<{ signedIn: Page }, { sshd: Sshd; hub: Hub }>({
  sshd: [
    async ({}, use) => {
      const s = await Sshd.start();
      await use(s);
      s.stop();
    },
    { scope: "worker" },
  ],
  hub: [
    async ({}, use) => {
      const h = await Hub.start();
      await use(h);
      await h.stop();
    },
    { scope: "worker" },
  ],
  signedIn: async ({ page, hub }, use) => {
    const wrong: string[] = [];
    page.on("pageerror", (e) => wrong.push(String(e)));
    page.on("console", (m) => m.type() === "error" && wrong.push(m.text()));
    await signIn(page, hub);
    await use(page);
    const problem = await page.evaluate(() => window.core?.status.problem).catch(() => undefined);
    if (problem) wrong.push(problem);
    expect(wrong.filter((w) => !/Failed to load resource/.test(w))).toEqual([]);
  },
});
export async function signIn(page: Page, hub: Hub) {
  const key = hub.signIn.split("#key=")[1];
  const r = await page.request.post(`${hub.url}/api/session`, { data: { key, label: "test" }, headers: { origin: hub.url } });
  expect(r.ok()).toBe(true);
}
export { expect };
