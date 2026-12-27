// Firestore emulator behind the real host names, so the app runs exactly as delivered; sign-in is a stand-in.
import { chromium, type Browser } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer as createProxy, request } from "node:http";
import { createServer } from "node:https";
import { connect, type AddressInfo } from "node:net";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { freePort, until } from "./world";

const owner = "ann";
const rules = (name: string) => readFileSync(resolve(import.meta.dirname, "../../services/firebase", name), "utf8");
export const project = "demo-moor";

function emulator(): string | undefined {
  const dir = join(homedir(), ".cache/firebase/emulators");
  const all = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith(".jar")).sort() : [];
  return process.env.FIRESTORE_EMULATOR_JAR ?? (all.length ? join(dir, all.at(-1)!) : undefined);
}
const part = (v: object) => Buffer.from(JSON.stringify(v)).toString("base64url");
/** Every sign-in has a time of its own, which its tokens keep. */
let times = Math.floor(Date.now() / 1000) - 5000;
export const refreshToken = (uid: string) => `refresh-${uid}-${times++}`;
export function idToken(uid: string, signedIn: number) {
  const now = Math.floor(Date.now() / 1000);
  return `${part({ alg: "none", typ: "JWT" })}.${part({ iss: `https://securetoken.google.com/${project}`, aud: project, sub: uid, user_id: uid, iat: now, auth_time: signedIn, exp: now + 3600, firebase: { identities: {}, sign_in_provider: "google.com" } })}.`;
}

export class Google {
  /** Everything the pages sent and got. */
  traffic = "";
  online = true;
  /** Accounts that were deleted. */
  deleted = new Set<string>();
  private constructor(private dir: string, private java: ChildProcess, private servers: { close(): unknown }[], readonly browser: Browser) {}
  static installed = !!emulator();
  static async start({ everyone = false } = {}) {
    const dir = mkdtempSync(join(tmpdir(), "google-"));
    const p = (n: string) => join(dir, n);
    writeFileSync(p("firestore.rules"), everyone ? rules("everyone.rules") : rules("firestore.rules").replace("YOUR-ACCOUNT-ID", owner));
    const port = await freePort();
    const java = spawn("java", ["-jar", emulator()!, "--host", "127.0.0.1", "--port", String(port), "--rules", p("firestore.rules")], { cwd: dir, stdio: "ignore" });
    execFileSync("openssl", ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2", "-subj", "/CN=googleapis.com", "-keyout", p("key"), "-out", p("cert")], { stdio: "ignore" });
    let g: Google;
    const server = createServer({ key: readFileSync(p("key")), cert: readFileSync(p("cert")) }, (q, a) => {
      const chunks: Buffer[] = [];
      q.on("data", (c) => chunks.push(c)).on("end", () => {
        const body = Buffer.concat(chunks);
        const cors = { "access-control-allow-origin": q.headers.origin ?? "*", "access-control-allow-headers": "authorization,content-type", "access-control-allow-methods": "POST" };
        if (!g.online) return void q.socket.destroy();
        if (q.method === "OPTIONS") return void a.writeHead(200, cors).end();
        if (q.headers.host === "securetoken.googleapis.com") {
          const given = new URLSearchParams(body.toString()).get("refresh_token")!;
          const [, uid, at] = given.split("-") as [string, string, string];
          if (g.deleted.has(uid)) return void a.writeHead(400, { ...cors, "content-type": "application/json" }).end(JSON.stringify({ error: { code: 400, message: "USER_NOT_FOUND" } }));
          return void a.writeHead(200, { ...cors, "content-type": "application/json" }).end(JSON.stringify({ id_token: idToken(uid, Number(at)), user_id: uid, refresh_token: given, expires_in: "3600" }));
        }
        if (q.headers.host === "identitytoolkit.googleapis.com") {
          g.deleted.add(JSON.parse(Buffer.from(JSON.parse(body.toString()).idToken.split(".")[1], "base64url").toString()).sub);
          return void a.writeHead(200, { ...cors, "content-type": "application/json" }).end("{}");
        }
        g.traffic += q.url + body.toString();
        const { origin, host, ...headers } = q.headers;
        const r = request({ port, host: "127.0.0.1", path: q.url, method: q.method, headers }, (r) => {
          const { "access-control-allow-origin": _, ...given } = r.headers;
          a.writeHead(r.statusCode!, { ...given, ...cors });
          r.on("data", (c) => (g.traffic += c)).pipe(a);
        });
        r.on("error", () => a.destroy()).end(body);
      });
    });
    await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
    const here = (server.address() as AddressInfo).port;
    // The pages' only way out. It leads to the hosts above and nowhere else.
    const proxy = createProxy((_, a) => void a.writeHead(502).end());
    proxy.on("connect", (q, socket, head) => {
      socket.on("error", () => {});
      if (!/^(firestore|securetoken|identitytoolkit)\.googleapis\.com:443$/.test(q.url!)) return void socket.end("HTTP/1.1 502 Not here\r\n\r\n");
      const inner = connect(here, "127.0.0.1", () => {
        socket.write("HTTP/1.1 200 OK\r\n\r\n");
        inner.write(head);
        socket.pipe(inner).pipe(socket);
      });
      inner.on("error", () => socket.destroy());
    });
    await new Promise<void>((r) => proxy.listen(0, "127.0.0.1", r));
    const browser = await chromium.launch({
      executablePath: process.env.CHROMIUM,
      args: ["--ignore-certificate-errors"],
      proxy: { server: `http://127.0.0.1:${(proxy.address() as AddressInfo).port}`, bypass: "127.0.0.1" },
    });
    g = new Google(dir, java, [server, proxy], browser);
    await until("the emulator", () => fetch(`http://127.0.0.1:${port}/`).then((r) => r.ok, () => false), 30_000);
    return g;
  }
  async stop() {
    await this.browser.close();
    this.servers.forEach((s) => s.close());
    this.java.kill();
    rmSync(this.dir, { recursive: true, force: true });
  }
}
