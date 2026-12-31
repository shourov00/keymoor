import { browserName } from "../core/hub";
import type { Finding, Level, Sample, SecurityFacts, ServerFacts } from "../core/types";
import type { CoreError } from "../core/client";
import { attempt, core, find, title, toast, vault } from "./core";
import { known, looking, remote, watcher, type Remote } from "./remote";
import { server } from "./servers";
import { go, place } from "./sessions";
import { Store } from "./store";

export type What =
  | { kind: "web"; url: string; method: string; headers: [string, string][]; body: string; expect: string; contains: string; lacks: string; follow: boolean; ignore_certificate: boolean; certificate_days: number }
  | { kind: "port"; host: string; port: number }
  | { kind: "ping"; host: string }
  | { kind: "dns"; host: string; record: string; server: string; expect: string }
  | { kind: "heartbeat"; grace: number }
  | { kind: "server"; limits: { cpu: number; memory: number; disk: number; minutes: number }; host: string | null; security?: boolean; containers?: boolean };
export type MonitorConfig = { name: string; every: number; timeout: number; tries: number; remind: number; channels: number[] | null; paused: boolean; quiet_until: number } & What;
export type MonitorState = "waiting" | "up" | "unsure" | "down" | "paused";
/** When, 0 down 1 up 2 not sure, milliseconds. */
export type Beat = [at: number, state: number, ms: number | null];
export type Monitor = MonitorConfig & {
  id: number;
  token: string | null;
  beats: Beat[];
  troubles: { kind: string; reason: string; began: number }[];
  day: number | null;
  month: number | null;
  state: MonitorState;
  since: number;
  reason: string;
  certificate: { until: number; issuer: string } | null;
  facts: ServerFacts | null;
  sample: Sample | null;
  container_report?: ContainerReport | null;
};
export interface Container { name: string; state: string; status: string }
export type ContainerReport = { kind: "list"; list: Container[] } | { kind: "missing" } | { kind: "closed" };
export interface Point { at: number; up: number; down: number; ms: number | null; slowest: number | null }
export interface Numbers { at: number; cpu: number; cpu_top: number; memory: number; memory_top: number; disk: number; load: number; received: number; sent: number }
export interface Incident { kind: string; reason: string; began: number; ended: number | null }
export interface MonitorHistory { step: number; points: Point[]; numbers: Numbers[]; incidents: Incident[]; uptime: Record<"day" | "week" | "month" | "quarter" | "year", number | null>; days: { at: number; up: number; down: number }[] }
/** What a server told about how it is locked, and what changed since it is watched. */
export interface SecurityWatch {
  at: number | null; facts: SecurityFacts | null; findings: Finding[] | null; failed_day: number; failed_week: number;
  events: { at: number; level: Level; title: string; text: string }[];
  logins: { who: string; first: number; last: number; times: number }[];
}
export interface Channel { id: number; name: string; on: boolean; problem: string | null; device?: string; kind: "push" | "email" | "telegram" | "slack" | "discord" | "ntfy" | "webhook"; [more: string]: unknown }

export type MonitorTab = "monitors" | "notifications" | "status";
interface Watching {
  list: Monitor[] | null;
  /** How other machines reach the hub, if someone told it. */
  address: string | null;
  problem: string;
  open: number | null;
  tab: MonitorTab;
  channels: Channel[] | null;
  key: string;
}
export const monitors = new Store<Watching>({ list: null, address: null, problem: "", open: null, tab: "monitors", channels: null, key: "" });

const rank = (m: Monitor) => (m.state === "down" ? 0 : m.troubles.length || m.state === "unsure" ? 1 : m.state === "paused" ? 3 : 2);
type Seen = Pick<Watching, "list" | "address" | "problem">;
const nothing: Seen = { list: null, address: null, problem: "" };
const keyOf = (at: Remote | null) => at?.server ?? "";
/** What each hub said last, by the server it is on. This app's own is under "". */
export const seen = new Store<{ by: Record<string, Seen> }>({ by: {} });
export const seenAt = (by: Record<string, Seen>, at: Remote | null) => by[keyOf(at)] ?? nothing;
export const countDown = ({ by }: { by: Record<string, Seen> }) => Object.values(by).reduce((n, { list }) => n + (list?.filter((m) => m.state === "down").length ?? 0), 0);

async function refreshAt(from: Remote | null) {
  if (from && remote.value.removing.includes(from.server)) return;
  const told = (v: Partial<Seen>) => {
    seen.set(({ by }) => ({ by: { ...by, [keyOf(from)]: { ...seenAt(by, from), ...v } } }));
    if (remote.value.at === from) monitors.set(v);
  };
  const used = () => !from || remote.value.all.includes(from);
  try {
    const r = await watcher<{ monitors: Monitor[]; address: string; public: boolean }>("monitors", { at: from });
    if (!used()) return;
    r.monitors.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }));
    told({ list: r.monitors, address: r.public ? r.address : null, problem: "" });
  } catch (e) {
    if (used()) told({ problem: (e as Error).message });
    else if ((e as CoreError).kind === "signed_out") toast((e as Error).message, { kind: "bad" });
  }
}
export async function refreshMonitors() {
  await known;
  await refreshAt(remote.value.at);
}
const asked = new Set<string>();
/** A server that is down answers later than the next round. */
async function refreshAll() {
  await known;
  await Promise.all([null, ...remote.value.all].filter((at) => !asked.has(keyOf(at))).map((at) => (asked.add(keyOf(at)), refreshAt(at).finally(() => asked.delete(keyOf(at))))));
}
export async function refreshChannels() {
  await known;
  const from = remote.value.at;
  const r = await watcher<{ channels: Channel[]; push_key: string }>("channels", { at: from });
  if (remote.value.at === from) monitors.set({ channels: r.channels, key: r.push_key });
}
let round = 0;
setInterval(() => {
  round++;
  if (document.hidden || !vault.value.ready) return;
  // Now and then for the mark in the sidebar, often while it is on the screen.
  if (round % 6 === 0) void refreshAll();
  else if (looking()) void refreshMonitors();
}, 5000);
let ready = false;
vault.subscribe(() => { if (vault.value.ready !== ready && (ready = vault.value.ready)) void refreshAll(); });
let shown = remote.value.at;
remote.subscribe(() => {
  const { at, all } = remote.value;
  if (Object.keys(seen.value.by).some((k) => k && !all.some((r) => r.server === k))) seen.set(({ by }) => ({ by: Object.fromEntries(Object.entries(by).filter(([k]) => !k || all.some((r) => r.server === k))) }));
  if (at === shown) return;
  shown = at;
  monitors.set({ ...seenAt(seen.value.by, at), channels: null, open: null });
  if (vault.value.ready) void refreshMonitors();
});

export function configOf(m: Monitor): MonitorConfig {
  const { id, token, beats, troubles, day, month, state, since, reason, certificate, facts, sample, ...config } = m;
  return config as MonitorConfig;
}
export async function saveMonitor(id: number | null, m: MonitorConfig): Promise<{ id: number; token: string | null }> {
  const r = id === null ? await watcher<{ id: number; token: string | null }>("monitors", { body: m }) : (await watcher(`monitors/${id}`, { method: "PUT", body: m }), { id, token: null });
  await refreshMonitors();
  return r;
}
export async function removeMonitor(id: number) {
  await watcher(`monitors/${id}`, { method: "DELETE" });
  if (monitors.value.open === id) monitors.set({ open: null });
  await refreshMonitors();
}
export function showMonitor(id: number | null) {
  monitors.set({ open: id, tab: "monitors" });
  if (place.value.view !== "section" || place.value.section !== "monitor") go("monitor");
}

const watching = (list: Monitor[] | null, host: string) => list?.find((m) => m.kind === "server" && m.host === host);
const monitorOf = (host: string) => watching(monitors.value.list, host);
/** The monitor of a server and the hub it is on, the one on the screen first. */
export function watchOf(host: string): { at: Remote | null; monitor: Monitor } | undefined {
  for (const at of [remote.value.at, null, ...remote.value.all]) {
    const monitor = watching(seenAt(seen.value.by, at).list, host);
    if (monitor) return { at, monitor };
  }
}
/** Puts the reporter on a server over SSH. `address` is the hub as the server reaches it. */
export async function watchServer(host: string, address: string, security: boolean, containers: boolean): Promise<number> {
  if (!monitors.value.list) await refreshMonitors();
  const old = monitorOf(host);
  if (old?.kind === "server" && (!!old.security !== security || !!old.containers !== containers)) await saveMonitor(old.id, { ...configOf(old), security, containers } as MonitorConfig);
  const { id, token } = old ?? (await saveMonitor(null, {
    kind: "server", host, security, containers, limits: { cpu: 90, memory: 90, disk: 90, minutes: 5 }, name: title(find("host", host)!.value), every: 60, timeout: 10, tries: 1, remind: 0, channels: null, paused: false, quiet_until: 0,
  }));
  try {
    await (await server(host).link()).report(`${address.trim().replace(/\/+$/, "")}/api/agent/${token}`, security);
  } catch (e) {
    if (!old) await removeMonitor(id).catch(() => {});
    throw e;
  }
  await refreshMonitors();
  return id;
}
export const forgetServer = async (host: string) => (await server(host).link()).report(null);

const bytes = (t: string) => Uint8Array.from(atob(t.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
async function fingerprint(endpoint: string) {
  const h = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(endpoint));
  return [...new Uint8Array(h, 0, 8)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
export type Here = "on" | "off" | "blocked" | "home-screen" | "insecure" | "impossible";
export const thisDevice = new Store<{ state: Here; id: string }>({ state: "off", id: "" });

export async function lookHere() {
  const apple = /iPhone|iPad/.test(navigator.userAgent) || (/Mac/.test(navigator.platform) && navigator.maxTouchPoints > 1);
  // A server's monitor cannot reach this window's own notifications.
  if (remote.value.at) return thisDevice.set({ state: "impossible" });
  if (!isSecureContext) return thisDevice.set({ state: "insecure" });
  if (!("serviceWorker" in navigator) || !("PushManager" in window) || !("Notification" in window)) return thisDevice.set({ state: apple ? "home-screen" : "impossible" });
  if (Notification.permission === "denied") return thisDevice.set({ state: "blocked" });
  const s = await (await navigator.serviceWorker.getRegistration())?.pushManager.getSubscription();
  if (!s) return thisDevice.set({ state: "off", id: "" });
  const id = await fingerprint(s.endpoint);
  const known = monitors.value.channels?.some((c) => c.device === id);
  thisDevice.set({ state: known ? "on" : "off", id });
}
export async function tellHere() {
  // Asked first: some browsers allow the question only directly after a tap.
  if ((await Notification.requestPermission()) !== "granted") {
    await lookHere();
    throw new Error("The browser did not allow notifications.");
  }
  await navigator.serviceWorker.register("/sw.js");
  const { pushManager } = await navigator.serviceWorker.ready;
  const key = bytes(monitors.value.key);
  let s = await pushManager.getSubscription();
  const old = s?.options.applicationServerKey;
  if (s && old && new Uint8Array(old).some((b, i) => b !== key[i])) {
    // From another hub, or this one before it was set up again.
    await s.unsubscribe();
    s = null;
  }
  s ??= await pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  const { endpoint, keys } = s.toJSON();
  const r = await watcher<{ id: number }>("channels", { body: { kind: "push", name: browserName(), on: true, endpoint, ...keys } });
  await refreshChannels();
  await lookHere();
  return r.id;
}
export async function removeChannel(c: Channel) {
  await watcher(`channels/${c.id}`, { method: "DELETE" });
  if (c.device && c.device === thisDevice.value.id) await (await (await navigator.serviceWorker.getRegistration())?.pushManager.getSubscription())?.unsubscribe();
  await refreshChannels();
  await lookHere();
}

export function followMessages() {
  const open = (id: string | number | null) => showMonitor(id === null || id === "" ? null : Number(id));
  const at = location.hash.match(/^#monitor(?:=(\d+))?$/);
  if (at) {
    history.replaceState(null, "", location.pathname);
    open(at[1] ?? null);
  }
  const told = (e: MessageEvent) => { if (e.data && "monitor" in e.data) open(e.data.monitor); };
  navigator.serviceWorker?.addEventListener("message", told);
  return () => navigator.serviceWorker?.removeEventListener("message", told);
}
core.on("vault", (v: { state: string }) => v.state === "open" || monitors.set({ open: null }));
export const checkNow = (id: number) => attempt(watcher(`monitors/${id}/check`, { method: "POST" }).then(() => new Promise((r) => setTimeout(r, 900))).then(refreshMonitors));
