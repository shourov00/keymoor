// In an app the monitor can be one on a server, which goes on when this computer is off. It is reached
// through SSH, and nothing of it is open to the internet. Such a monitor can only measure its own server,
// so there can be one on each.
import { CoreError, type Asker, type Door } from "../core/client";
import { browserName, hub } from "../core/hub";
import type { HubAccess, HubOnServer } from "../core/types";
import { askInDialog, closeDialog, core, find, overlay, title, vault } from "./core";
import { place } from "./sessions";
import { server } from "./servers";
import { Store } from "./store";

export interface Remote { server: string; port: number; cookie: string }
interface Remotes {
  /** The one on the screen, or null for this app's own. */
  at: Remote | null;
  all: Remote[];
  /** By server, after a login that failed: trying it every few seconds would lock the user out. */
  waits: Record<string, string>;
  /** Servers that the monitor is being taken off. */
  removing: string[];
}
export const remote = new Store<Remotes>({ at: null, all: [], waits: {}, removing: [] });
export const waitsNow = ({ at, waits }: Remotes) => (at && waits[at.server]) || "";
const doors = new Map<string, { to: string; opening: Promise<Door> }>();
const signingIn = new Set<string>();

export const serverName = (at: Remote | null = remote.value.at) => {
  const h = at && find("host", at.server);
  return h ? title(h.value) : "a host that was deleted";
};
export const looking = () => place.value.view === "section" && place.value.section === "monitor";
/** Without anyone looking, a question for a password would come out of nowhere. */
const asker = (host: string): Asker => async (q, settled) =>
  signingIn.has(host) || (remote.value.at?.server === host && looking()) ? askInDialog("Monitor")(q, settled) : null;

function shut(host: string) {
  void doors.get(host)?.opening.then((d) => d.close()).catch(() => {});
  doors.delete(host);
}
async function ask(at: Remote, path: string, method: string, body?: unknown): Promise<{ status: number; headers: Record<string, string>; text: string }> {
  const to = `${at.server}:${at.port}`;
  let door = doors.get(at.server);
  if (door?.to !== to) {
    shut(at.server);
    door = { to, opening: core.openDoor(at.server, at.port, asker(at.server)) };
    doors.set(at.server, door);
  }
  const headers: Record<string, string> = { Origin: `http://127.0.0.1:${at.port}`, ...(at.cookie && { Cookie: at.cookie }), ...(body !== undefined && { "Content-Type": "application/json" }) };
  try {
    const r = await (await door.opening).ask(method, `/api/${path}`, headers, body === undefined ? undefined : new TextEncoder().encode(JSON.stringify(body)));
    return { ...r, text: new TextDecoder().decode(r.body) };
  } catch (e) {
    const { kind, message } = e as CoreError;
    if (remote.value.all.includes(at) && (kind === "cancelled" || kind === "login")) wait(at, kind === "login" ? message : "The app is not logged in to the server that the monitor is on.");
    if (doors.get(at.server) === door) shut(at.server);
    throw e;
  }
}
/** Like `hub`, but asks the one that watches: this app's own, or one on a server. That is the one on the screen unless `at` names another. */
export async function watcher<T = null>(path: string, { at = remote.value.at, ...options }: { method?: string; body?: unknown; at?: Remote | null } = {}): Promise<T> {
  if (!at) return hub<T>(path, options);
  const waits = remote.value.waits[at.server];
  if (waits) throw new CoreError("offline", waits);
  const r = await ask(at, path, options.method ?? (options.body === undefined ? "GET" : "POST"), options.body);
  const value = r.text && r.headers["content-type"]?.includes("json") ? JSON.parse(r.text) : null;
  if (r.status >= 200 && r.status < 300) return value;
  if (r.status === 401) {
    if (remote.value.all.includes(at)) {
      // An open question is about this monitor, and its answer must not reach the next one.
      if (remote.value.at === at && looking()) overlay.value.confirm?.done(false), closeDialog();
      shut(at.server);
      await forget(at);
    }
    throw new CoreError("signed_out", `The monitor on ${serverName(at)} does not know this device any more. Connect it again.`);
  }
  throw new CoreError("failed", value?.error ?? `The monitor answered with ${r.status}.`);
}

function wait(at: Remote, why: string) {
  remote.set(({ waits }) => ({ waits: { ...waits, [at.server]: why } }));
}
async function keep(all: Remote[], at: Remote | null) {
  remote.set(({ waits }) => ({ all, at, waits: Object.fromEntries(Object.entries(waits).filter(([s]) => all.some((r) => r.server === s))) }));
  await core.data("set_local", { name: "hub-on-server", text: at ? JSON.stringify(at) : "" });
  await core.data("set_local", { name: "hubs-on-servers", text: JSON.stringify(all) });
}
const having = (all: Remote[], at: Remote) => (all.some((r) => r.server === at.server) ? all.map((r) => (r.server === at.server ? at : r)) : [...all, at]);
function forget(gone: Remote) {
  const all = remote.value.all.filter((r) => r !== gone);
  return keep(all, remote.value.at === gone ? (all.at(-1) ?? null) : remote.value.at);
}
/** Shows another monitor; null is this app's own. */
export async function choose(at: Remote | null) {
  if (at === remote.value.at || (at && !remote.value.all.includes(at))) return;
  if (at) wait(at, "");
  await keep(remote.value.all, at);
}
async function signIn(host: string, { port, key }: HubAccess) {
  signingIn.add(host);
  try {
    const at = { server: host, port, cookie: "" };
    const r = await ask(at, "session", "POST", { key, label: browserName() });
    const cookie = r.headers["set-cookie"]?.split(";")[0];
    if (r.status >= 300 || !cookie?.startsWith("hub=")) throw new CoreError("failed", "The monitor did not let this device in.");
    const joined = { ...at, cookie };
    wait(joined, "");
    await keep(having(remote.value.all, joined), joined);
  } finally {
    signingIn.delete(host);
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
/** Forgets the monitor first: a server that is down would hold this up until the connection times out. */
export async function leave(at: Remote) {
  await forget(at);
  void ask(at, "session", "DELETE").catch(() => {}).finally(() => {
    if (!signingIn.has(at.server) && !remote.value.all.some((r) => r.server === at.server)) shut(at.server);
  });
}
/** Takes the monitor off its server, with everything it knows. */
export async function uninstall(at: Remote) {
  remote.set(({ removing }) => ({ removing: [...removing, at.server] }));
  try {
    await asRoot(at.server, async () => (await server(at.server).link()).hubRemove());
    shut(at.server);
    await forget(at);
  } catch (e) {
    const { kind, message } = e as CoreError;
    if (kind === "cancelled") throw e;
    throw new CoreError(kind, `${message.replace(/\.$/, "")}. The monitor is still on ${serverName(at)}. If you cannot reach it any more, choose “Disconnect this device” instead.`);
  } finally {
    remote.set(({ removing }) => ({ removing: removing.filter((s) => s !== at.server) }));
  }
}
export const tryAgain = () => remote.value.at && wait(remote.value.at, "");

const local = async <T,>(name: string): Promise<T | null> => {
  const text = await core.data<string | null>("local", { name });
  return text ? JSON.parse(text) : null;
};
/** Settled once it is known which monitors this device uses. */
export let known: Promise<void> = Promise.resolve();
let open = false;
vault.subscribe(() => {
  if (vault.value.ready === open) return;
  open = vault.value.ready;
  if (!open) return [...doors.keys()].forEach(shut), remote.set({ at: null, all: [], waits: {}, removing: [] });
  // Version 0.13.0 and older stored only the one on the screen.
  known = Promise.all([local<Remote>("hub-on-server"), local<Remote[]>("hubs-on-servers")]).then(([at, all]) => remote.set({ at, all: at ? having(all ?? [], at) : (all ?? []) })).catch(() => {});
});
