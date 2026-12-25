import { android, saveInDownloads } from "./android";
import { Client, CoreError } from "../core/client";
import { browserName } from "../core/hub";
import type { Entry, FirebaseSession, HighlightRule, Host, Question, SyncStatus, Theme, Values, VaultStatus } from "../core/types";
import { Store, useStore } from "./store";

export const core = new Client();

export const vault = new Store<{ status: VaultStatus; crashed: string | null; ready: boolean }>({ status: core.status, crashed: null, ready: false });

const kinds = ["host", "group", "identity", "key", "snippet", "snippet_folder", "known_host", "port_rule", "cloud_account", "workspace", "theme", "session_log"] as const;
type Listed = (typeof kinds)[number];
type Library = { [K in Listed]: Entry<Values[K]>[] } & { recent: { host_id: string; at: number }[]; themes: Theme[] };
export const library = new Store<Library>({ ...(Object.fromEntries(kinds.map((k) => [k, []])) as never as Library), recent: [], themes: [] });
export const useItems = <K extends Listed>(kind: K): Entry<Values[K]>[] => useStore(library, (l) => l[kind]) as Entry<Values[K]>[];
const index = new WeakMap<object, Map<string, unknown>>();
export function find<K extends Listed>(kind: K, id: string | null | undefined): Entry<Values[K]> | undefined {
  if (!id) return undefined;
  const list = library.value[kind] as Entry<Values[K]>[];
  let byId = index.get(list) as Map<string, Entry<Values[K]>> | undefined;
  if (!byId) index.set(list, (byId = new Map(list.map((e) => [e.id, e]))));
  return byId.get(id);
}

const byLabel = (a: Entry<{ label?: string; name?: string }>, b: typeof a) =>
  (a.value.label ?? a.value.name ?? "").localeCompare(b.value.label ?? b.value.name ?? "", undefined, { numeric: true, sensitivity: "base" });

async function refresh(changed: readonly string[] | null) {
  const wanted = kinds.filter((k) => !changed || changed.includes(k));
  const lists = await Promise.all(wanted.map((k) => core.list(k)));
  const fresh = Object.fromEntries(wanted.map((k, i) => [k, k === "session_log" ? (lists[i] as Entry<{ started_at: number }>[]).sort((a, b) => b.value.started_at - a.value.started_at) : (lists[i] as never[]).sort(byLabel)]));
  library.set(fresh as never);
}
export async function refreshRecent() {
  library.set({ recent: await core.data("recent", { limit: 24 }) });
}

core.on("vault", async (status: VaultStatus) => {
  vault.set({ status });
  if (status.state !== "open") return vault.value.ready && vault.set({ ready: false });
  if (vault.value.ready) return;
  library.set({ themes: await core.data("themes") });
  await Promise.all([refresh(null), refreshRecent(), loadPreferences()]);
  vault.set({ ready: true });
});
export const sync = new Store<SyncStatus>({ phase: "off", problem: null, last: null, project: null, uid: "", email: "", waiting: [] });
core.on("sync", (s: SyncStatus) => sync.set(s));
core.on("arrivals", (list: FirebaseSession[]) => list.forEach((s) => toast(`${s.about.label} signed in to your account. If this was not you, sign it out in the settings under Devices.`, { kind: "bad" })));
void core.call("browserIs", browserName()).catch(() => {});
void core.call<SyncStatus>("syncStatus").then((s) => sync.set(s), () => {});
core.on("save_failed", (why: string) => toast(`The browser could not store your last change: ${why}`, { kind: "bad" }));
core.on("crashed", (crashed: string) => vault.set({ crashed }));
let due = new Set<string>();
core.on("changed", (list: string[] | null) => {
  if (!vault.value.ready) return;
  // Many changes at once, such as an import, are one refresh.
  if (!due.size) setTimeout(() => {
    const now = [...due];
    due = new Set();
    if (vault.value.status.state !== "open") return;
    refresh(now.includes("*") ? null : now).catch(report);
    if (now.includes("setting") || now.includes("*")) loadPreferences().catch(report);
  }, 20);
  for (const k of list ?? ["*"]) due.add(k);
});

/** Settings that follow the user. Names and values are those of the native apps. */
export interface Preferences {
  appearance: "system" | "light" | "dark";
  hostLayout: "grid" | "list";
  hostSort: "custom" | "name" | "recent";
  lightTheme: string;
  darkTheme: string;
  themeFollowsSystem: boolean;
  fontName: string;
  fontSize: number;
  lineLimit: number;
  cursor: "block" | "bar" | "underline";
  cursorBlinks: boolean;
  minimumContrast: number;
  brightBold: boolean;
  bell: "none" | "sound" | "flash" | "both";
  highlight: boolean;
  highlightRules: (Omit<HighlightRule, "ignore_case"> & { ignoreCase: boolean })[];
  suggestions: boolean;
  suggestWhileTyping: boolean;
  optionIsMeta: boolean;
  copyOnSelect: boolean;
  rightClickPastes: boolean;
  confirmMultilinePaste: boolean;
  remoteClipboard: boolean;
  confirmClose: boolean;
  restoreTabs: boolean;
  keepHistory: boolean;
  notifyWhenDone: boolean;
  showHiddenFiles: boolean;
  colorTabs: boolean;
  /** The user's Wazuh server as their servers reach it, and where its dashboard is. */
  wazuhServer: string;
  wazuhDashboard: string;
}
const defaults: Preferences = {
  appearance: "system", hostLayout: "grid", hostSort: "name", lightTheme: "", darkTheme: "", themeFollowsSystem: false, fontName: "", fontSize: 13,
  lineLimit: 10000, cursor: "block", cursorBlinks: true, minimumContrast: 1, brightBold: true, bell: "flash", highlight: true, highlightRules: [],
  suggestions: true, suggestWhileTyping: true, optionIsMeta: true, copyOnSelect: false, rightClickPastes: false, confirmMultilinePaste: true,
  remoteClipboard: true, confirmClose: true, restoreTabs: true, keepHistory: true, notifyWhenDone: true, showHiddenFiles: false, colorTabs: true, wazuhServer: "", wazuhDashboard: "",
};
export const preferences = new Store<Preferences>(defaults);
export const usePreference = <K extends keyof Preferences>(k: K) => useStore(preferences, (p) => p[k]);

async function loadPreferences() {
  const names = Object.keys(defaults) as (keyof Preferences)[];
  const texts = await Promise.all(names.map((name) => core.data<string | null>("preference", { name })));
  const rules = await core.data<HighlightRule[]>("default_rules");
  const next: Record<string, unknown> = { ...defaults, highlightRules: rules.map(({ ignore_case, ...r }) => ({ ...r, ignoreCase: ignore_case })) };
  names.forEach((n, i) => {
    try {
      if (texts[i]) next[n] = JSON.parse(texts[i])[0];
    } catch {} // Written by a newer version in a way this one does not know.
  });
  const same = JSON.stringify(next) === JSON.stringify(preferences.value);
  if (!same) preferences.set(next as never);
  await applyRules();
}
export async function setPreference<K extends keyof Preferences>(name: K, value: Preferences[K]) {
  preferences.set({ [name]: value } as never);
  await core.data("set_preference", { name, text: JSON.stringify([value]) }).catch(report);
  if (name === "highlight" || name === "highlightRules") await applyRules();
}
function applyRules(): Promise<string[]> {
  const { highlight, highlightRules } = preferences.value;
  return core.data("set_rules", { rules: highlight ? highlightRules.map(({ ignoreCase, ...r }) => ({ ...r, ignore_case: ignoreCase })) : [] });
}

const system = matchMedia("(prefers-color-scheme: light)");
export const look = new Store({ light: false });
export function applyLook() {
  const wanted = vault.value.ready ? preferences.value.appearance : (localStorage.getItem("look") ?? "system");
  localStorage.setItem("look", wanted);
  const light = wanted === "light" || (wanted === "system" && system.matches);
  document.documentElement.dataset.look = light ? "light" : "dark";
  document.querySelector('meta[name="theme-color"]')?.setAttribute("content", light ? "#ECEDF3" : "#0B0C12");
  android?.look(light);
  if (light !== look.value.light) look.set({ light });
}
system.addEventListener("change", applyLook);
preferences.subscribe(applyLook);
applyLook();

export function themeNamed(id: string | null | undefined): Theme | undefined {
  return id ? (find("theme", id)?.value ?? library.value.themes.find((t) => t.name === id)) : undefined;
}
export function defaultTheme(): Theme {
  const { themeFollowsSystem, lightTheme, darkTheme } = preferences.value;
  const light = themeFollowsSystem && look.value.light;
  const all = library.value.themes;
  return themeNamed(light ? lightTheme : darkTheme) ?? all.find((t) => t.is_dark !== light) ?? all[0];
}

export interface Toast { id: number; text: string; kind?: "bad" | "ok"; action?: { label: string; run: () => void } }
export interface Confirm { title: string; text: string; action: string; danger?: boolean; done: (yes: boolean) => void }
export interface Asked { question: Question; about?: string; done: (answer: unknown) => void }
export const overlay = new Store<{ toasts: Toast[]; confirm: Confirm | null; asked: Asked[]; menu: import("../ui").MenuAt | null; palette: boolean; dialog: React.ReactNode }>({
  toasts: [], confirm: null, asked: [], menu: null, palette: false, dialog: null,
});
let lastToast = 0;
export function toast(text: string, more: Omit<Toast, "id" | "text"> = {}) {
  const id = ++lastToast;
  overlay.set((o) => ({ toasts: [...o.toasts.filter((t) => t.text !== text).slice(-2), { id, text, ...more }] }));
  setTimeout(() => dismiss(id), more.kind === "bad" || more.action ? 8000 : 3500);
}
export const dismiss = (id: number) => overlay.set((o) => ({ toasts: o.toasts.filter((t) => t.id !== id) }));
export function report(e: unknown) {
  if (e instanceof CoreError && e.cancelled) return;
  console.warn(e);
  const text = e instanceof Error ? e.message : String(e);
  toast(text.charAt(0).toUpperCase() + text.slice(1), { kind: "bad" });
}
export const attempt = <T,>(work: Promise<T>): Promise<T | undefined> => work.catch((e) => (report(e), undefined));
export const confirm = (c: Omit<Confirm, "done">) =>
  new Promise<boolean>((done) => overlay.set({ confirm: { ...c, done: (yes) => (overlay.set({ confirm: null }), done(yes)) } }));
export const openMenu = (menu: import("../ui").MenuAt) => overlay.set({ menu });
export const openDialog = (dialog: React.ReactNode) => overlay.set({ dialog });
export const closeDialog = () => overlay.set({ dialog: null });

/** Questions without a terminal of their own are asked in a dialog, one after the other. */
export function askInDialog(about?: string) {
  return (question: Question, settled: AbortSignal) =>
    new Promise<unknown>((resolve) => {
      const a: Asked = { question, about, done: (answer) => (overlay.set((o) => ({ asked: o.asked.filter((x) => x !== a) })), resolve(answer)) };
      settled.addEventListener("abort", () => a.done(null));
      overlay.set((o) => ({ asked: [...o.asked, a] }));
    });
}
core.asker = askInDialog();

export const isMac = /Mac|iPhone|iPad/.test(navigator.platform);
export const count = (n: number, one: string, many = one + "s") => `${n.toLocaleString()} ${n === 1 ? one : many}`;
export const title = (h: Host) => h.label || h.address;
export async function copy(text: string, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
    toast(what, { kind: "ok" });
  } catch {
    toast("The browser did not allow copying.", { kind: "bad" });
  }
}
export function save(blob: Blob, name: string) {
  if (android) return void saveInDownloads(android, blob, name).then((ok) => (ok ? toast(`“${name}” is in Downloads`, { kind: "ok" }) : toast(`“${name}” could not be saved.`, { kind: "bad" })));
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
}
export function pick(options: { multiple?: boolean; folder?: boolean; accept?: string } = {}): Promise<File[]> {
  return new Promise((resolve) => {
    const i = document.createElement("input");
    i.type = "file";
    // Android's chooser has no folders for a page, only several files at once.
    i.multiple = !!options.multiple || (!!android && !!options.folder);
    i.webkitdirectory = !!options.folder && !android;
    if (options.accept) i.accept = options.accept;
    i.onchange = () => resolve([...(i.files ?? [])]);
    i.oncancel = () => resolve([]);
    i.click();
  });
}
const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
export function ago(seconds: number): string {
  const d = seconds - Date.now() / 1000;
  const a = Math.abs(d);
  if (a < 60) return "just now";
  if (a < 3600) return relative.format(Math.round(d / 60), "minute");
  if (a < 86400) return relative.format(Math.round(d / 3600), "hour");
  if (a < 86400 * 30) return relative.format(Math.round(d / 86400), "day");
  return new Date(seconds * 1000).toLocaleDateString(undefined, { dateStyle: "medium" });
}
export function bytes(n: number): string {
  if (n < 1000) return `${n} B`;
  let u = -1;
  do (n /= 1000), u++;
  while (n >= 999.5 && u < 4);
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${["kB", "MB", "GB", "TB", "PB"][u]}`;
}
export function duration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  const [d, h, m] = [Math.floor(s / 86400), Math.floor(s / 3600) % 24, Math.floor(s / 60) % 60];
  if (d) return `${d} d ${h} h`;
  if (h) return `${h} h ${m} min`;
  if (m) return `${m} min ${s % 60} s`;
  return `${s} s`;
}
