// In an app the monitor can be one on a server, which goes on when this computer is off. It is reached
// through SSH, and nothing of it is open to the internet.
import { CoreError, type Asker, type Door } from "../core/client";
import { browserName, hub } from "../core/hub";
import type { HubAccess, HubOnServer } from "../core/types";
import { askInDialog, core, find, title, vault } from "./core";
import { place } from "./sessions";
import { server } from "./servers";
import { Store } from "./store";

export interface Remote { server: string; port: number; cookie: string }
/** `waits` after a login that failed: trying it every few seconds would lock the user out of the server. */
export const remote = new Store<{ at: Remote | null; waits: string }>({ at: null, waits: "" });
let door: { to: string; opening: Promise<Door> } | null = null;
let asking = 0;

export const serverName = () => {
  const h = remote.value.at && find("host", remote.value.at.server);
  return h ? title(h.value) : "a host that was deleted";
};
/** Without anyone looking, a question for a password would come out of nowhere. */
const asker: Asker = async (q, settled) =>
  asking || (place.value.view === "section" && place.value.section === "monitor") ? askInDialog("Monitor")(q, settled) : null;

function shut() {
  void door?.opening.then((d) => d.close()).catch(() => {});
  door = null;
}
async function ask(at: Remote, path: string, method: string, body: unknown): Promise<{ status: number; headers: Record<string, string>; text: string }> {
  const to = `${at.server}:${at.port}`;
  if (door?.to !== to) {
    shut();
    door = { to, opening: core.openDoor(at.server, at.port, asker) };
  }
  const headers: Record<string, string> = { Origin: `http://127.0.0.1:${at.port}`, ...(at.cookie && { Cookie: at.cookie }), ...(body !== undefined && { "Content-Type": "application/json" }) };
  try {
    const r = await (await door.opening).ask(method, `/api/${path}`, headers, body === undefined ? undefined : new TextEncoder().encode(JSON.stringify(body)));
    return { ...r, text: new TextDecoder().decode(r.body) };
  } catch (e) {
    const { kind, message } = e as CoreError;
    if (at.cookie && (kind === "cancelled" || kind === "login")) remote.set({ waits: kind === "login" ? message : "The app is not logged in to the server that the monitor is on." });
    if (door?.to === to) shut();
    throw e;
  }
}
/** Like `hub`, but asks the one that watches: this app's own, or the one on a server. */
export async function watcher<T = null>(path: string, options: { method?: string; body?: unknown } = {}): Promise<T> {
  const { at, waits } = remote.value;
  if (!at) return hub<T>(path, options);
  if (waits) throw new CoreError("offline", waits);
  const r = await ask(at, path, options.method ?? (options.body === undefined ? "GET" : "POST"), options.body);
  const value = r.text && r.headers["content-type"]?.includes("json") ? JSON.parse(r.text) : null;
  if (r.status >= 200 && r.status < 300) return value;
  if (r.status === 401) {
    if (remote.value.at === at) await keep(null);
    throw new CoreError("signed_out", "The monitor does not know this device any more. Connect it again.");
  }
  throw new CoreError("failed", value?.error ?? `The monitor answered with ${r.status}.`);
}

async function keep(at: Remote | null) {
  await core.data("set_local", { name: "hub-on-server", text: at ? JSON.stringify(at) : "" });
  if (!at) shut();
  remote.set({ at, waits: "" });
}
async function signIn(host: string, { port, key }: HubAccess) {
  asking++;
  try {
    const at = { server: host, port, cookie: "" };
    const r = await ask(at, "session", "POST", { key, label: browserName() });
    const cookie = r.headers["set-cookie"]?.split(";")[0];
    if (r.status >= 300 || !cookie?.startsWith("hub=")) throw new CoreError("failed", "The monitor did not let this device in.");
    await keep({ ...at, cookie });
  } finally {
    asking--;
  }
}

/** The program for a server with this processor, which the app brings along. */
async function program(processor: string): Promise<Uint8Array | null> {
  const r = await fetch(`/monitor/hub-${encodeURIComponent(processor)}.gz`).catch(() => null);
  if (!r?.ok || r.headers.get("content-type")?.includes("html")) return null;
  return new Uint8Array(await r.arrayBuffer());
}
export type Step = "connecting" | "starting" | "signing-in" | number;
export const look = async (host: string): Promise<HubOnServer> => (await server(host).link()).hub();
/** Puts the monitor on a server, or this app's version in place of the one there, and connects this device. */
export async function install(host: string, found: HubOnServer, step: (s: Step) => void) {
  step("connecting");
  const p = await program(found.processor);
  if (!p) throw new CoreError("failed", "This copy of the app was built without the monitor for servers.");
  const link = await server(host).link();
  if (!server(host).view.value.root) await link.root(true);
  step(0);
  const s = server(host);
  s.sent = ([done, total]) => step(done < total ? done / Math.max(total, 1) : "starting");
  try {
    const access = await link.hubInstall(p);
    step("signing-in");
    await signIn(host, access);
  } finally {
    s.sent = null;
    if (!s.view.value.root) await link.root(false).catch(() => {});
  }
}
async function asRoot<T>(host: string, work: () => Promise<T>): Promise<T> {
  const s = server(host), link = await s.link();
  if (s.view.value.root) return work();
  await link.root(true);
  return work().finally(() => link.root(false).catch(() => {}));
}
export async function join(host: string, step: (s: Step) => void) {
  step("connecting");
  const access = await asRoot(host, async () => (await server(host).link()).hubAccess());
  step("signing-in");
  await signIn(host, access);
}
export async function hasUpdate(): Promise<boolean> {
  const at = remote.value.at;
  if (!at) return false;
  const found = await look(at.server);
  const p = found.build && (await program(found.processor));
  return !!p && (await core.call<string>("hubBuild", p)) !== found.build;
}
export async function leave() {
  await watcher("session", { method: "DELETE" }).catch(() => {});
  await keep(null);
}
/** Takes the monitor off its server, with everything it knows. */
export async function uninstall() {
  const at = remote.value.at;
  if (!at) return;
  await asRoot(at.server, async () => (await server(at.server).link()).hubRemove());
  await keep(null);
}
export const tryAgain = () => remote.set({ waits: "" });

/** Settled once it is known which monitor this device uses. */
export let known: Promise<void> = Promise.resolve();
let open = false;
vault.subscribe(() => {
  if (vault.value.ready === open) return;
  open = vault.value.ready;
  if (!open) return shut(), remote.set({ at: null, waits: "" });
  known = core.data<string | null>("local", { name: "hub-on-server" }).then((t) => { if (t) remote.set({ at: JSON.parse(t) }); }).catch(() => {});
});
