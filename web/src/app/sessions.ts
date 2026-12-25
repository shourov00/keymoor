// Terminals live outside of React, so moving a pane never redraws or loses one.
import type { WebglAddon } from "@xterm/addon-webgl";
import type { ITheme, Terminal } from "@xterm/xterm";
import type { TerminalLink } from "../core/client";
import type { Host, Question, SessionState, Settings, ShellEvent, Suggestion, Theme } from "../core/types";
import { shellApp } from "../product";
import { android } from "./android";
import { attempt, confirm, core, defaultTheme, find, isMac, library, look, overlay, preferences, refreshRecent, report, themeNamed, title, toast, vault } from "./core";
import { here } from "./here";
import { insert, leaves, map, neighbour, remove, type Tree } from "./layout";
import { Store } from "./store";
import { typeOnAndroid } from "./typing";

export interface SessionView {
  title: string;
  state: SessionState;
  steps: { kind: string; text: string }[];
  banner: string;
  question: { question: Question; done: (a: unknown) => void } | null;
  directory: string | null;
  running: string | null;
  lastExit: number | null;
  passwordPrompt: boolean;
  suggestions: Suggestion[];
  chosen: number;
  bell: boolean;
  recording: boolean;
  /** Scrolled away from the newest output. */
  back: boolean;
  control: boolean;
  alt: boolean;
  searching: boolean;
  progress: number | null;
}
export interface OpenOptions { command?: string; directory?: string; startup?: string }

/** A shell of this computer is a host without an address. */
const thisComputer = { label: "This computer", address: "", tags: [], notes: "", favorite: false, icon: shellApp, sort_order: 0 } as unknown as Host;

let last = 0;

export const palette = (t: Theme): ITheme => {
  const [black, red, green, yellow, blue, magenta, cyan, white, brightBlack, brightRed, brightGreen, brightYellow, brightBlue, brightMagenta, brightCyan, brightWhite] = t.ansi;
  return {
    foreground: t.foreground, background: t.background, cursor: t.cursor, cursorAccent: t.background, selectionBackground: t.selection,
    black, red, green, yellow, blue, magenta, cyan, white, brightBlack, brightRed, brightGreen, brightYellow, brightBlue, brightMagenta, brightCyan, brightWhite,
  };
};

let kit: typeof import("./xterm");
let loading: Promise<unknown> | undefined;
/** The terminal is almost half of the page's code, so it comes after the first screen. */
export const loadTerminals = () => (loading ??= import("./xterm").then((k) => (kit = k), (e) => { loading = undefined; throw e; }));
const whenLoaded = (f: () => void) => void (kit ? f() : loadTerminals().then(f, () => toast("The terminal could not be loaded. Try again.", { kind: "bad" })));

export class Session {
  readonly id = ++last;
  readonly view: Store<SessionView>;
  readonly term: Terminal;
  readonly element = document.createElement("div");
  readonly search = new kit.SearchAddon();
  private fit = new kit.FitAddon();
  private gl: WebglAddon | null = null;
  private link: TerminalLink | null = null;
  private opening = false;
  private closed = false;
  private settings: Settings | null = null;
  private asking: ReturnType<typeof setTimeout> | undefined;
  paint = "";
  /** Only for this session; undefined is the host's or the default. */
  theme: string | undefined;
  fontSize: number | undefined;

  /** Without a host it is a shell of this computer. */
  constructor(readonly hostId: string | null, readonly host: Host, readonly options: OpenOptions = {}) {
    this.view = new Store<SessionView>({
      title: "", state: { type: "connecting", attempt: 0 }, steps: [], banner: "", question: null, directory: null, running: null, lastExit: null,
      passwordPrompt: false, suggestions: [], chosen: -1, bell: false, recording: false, back: false, control: false, alt: false, searching: false, progress: null,
    });
    this.element.className = "terminal";
    const p = preferences.value;
    this.term = new kit.Terminal({
      allowProposedApi: true, scrollback: p.lineLimit, macOptionIsMeta: p.optionIsMeta, macOptionClickForcesSelection: true, cursorBlink: p.cursorBlinks,
      fontFamily: '"JetBrains Mono Variable", ui-monospace, Menlo, Consolas, monospace', customGlyphs: true, rescaleOverlappingGlyphs: true, smoothScrollDuration: 0,
      rightClickSelectsWord: false,
    });
    this.term.loadAddon(this.fit);
    this.term.loadAddon(this.search);
    this.term.loadAddon(new kit.Unicode11Addon());
    this.term.unicode.activeVersion = "11";
    this.term.loadAddon(new kit.WebLinksAddon((e, uri) => { if (/^https?:/.test(uri) && (e.metaKey || e.ctrlKey || matchMedia("(pointer: coarse)").matches)) window.open(uri, "_blank", "noopener"); }));
    this.term.onData((d) => this.typed(d));
    this.term.onBinary((d) => this.link?.write(Uint8Array.from(d, (c) => c.charCodeAt(0))));
    this.term.onResize(({ cols, rows }) => void this.link?.resize(cols, rows));
    this.term.onBell(() => this.rang());
    this.term.onScroll(() => this.scrolled());
    this.term.onSelectionChange(() => {
      if (preferences.value.copyOnSelect && this.term.hasSelection()) void navigator.clipboard.writeText(this.term.getSelection()).catch(() => {});
    });
    this.term.parser.registerOscHandler(52, (data) => {
      const text = data.slice(data.indexOf(";") + 1);
      // Programs may write to the clipboard if that is allowed. Reading it never is.
      if (text !== "?" && preferences.value.remoteClipboard) {
        try {
          void navigator.clipboard.writeText(new TextDecoder().decode(Uint8Array.from(atob(text), (c) => c.charCodeAt(0)))).catch(() => {});
        } catch {}
      }
      return true;
    });
    this.term.attachCustomKeyEventHandler((e) => this.key(e));
    this.style();
  }

  get name() {
    return title(this.host);
  }
  /** The one that the user gave the host or its group, or else its own. */
  get color(): string | null {
    return preferences.value.colorTabs ? this.settings?.color_tag ?? this.host.color_tag ?? this.paint : null;
  }
  get connected() {
    return this.view.value.state.type === "connected";
  }

  show(place: HTMLElement) {
    place.append(this.element);
    if (!this.term.element) {
      this.term.open(this.element);
      if (/Android/.test(navigator.userAgent)) typeOnAndroid(this.term);
    }
    if (!this.gl) {
      try {
        this.gl = new kit.WebglAddon();
        this.gl.onContextLoss(() => this.plain());
        this.term.loadAddon(this.gl);
      } catch {
        this.plain();
      }
    }
    this.resize();
    if (!this.opening) void this.open();
  }
  /** Browsers allow only a few of these at a time: hidden terminals give theirs back. */
  private plain() {
    this.gl?.dispose();
    this.gl = null;
  }
  hide() {
    this.element.remove();
    this.plain();
  }
  resize() {
    if (this.element.isConnected && this.element.clientWidth > 20) this.fit.fit();
  }
  colors(): Theme {
    return themeNamed(this.theme) ?? themeNamed(this.settings?.theme_id ?? this.host.theme_id) ?? defaultTheme();
  }
  style() {
    const p = preferences.value;
    const t = this.colors();
    const o = this.term.options;
    if (t) {
      o.theme = palette(t);
      this.element.style.background = t.background;
    }
    o.fontSize = this.fontSize ?? this.settings?.font_size ?? p.fontSize;
    o.cursorStyle = this.settings?.cursor_style ?? p.cursor;
    o.cursorBlink = p.cursorBlinks;
    o.minimumContrastRatio = p.minimumContrast;
    o.drawBoldTextInBrightColors = p.brightBold;
    o.scrollback = p.lineLimit;
    o.macOptionIsMeta = p.optionIsMeta;
    this.resize();
  }
  focus() {
    this.term.focus();
  }

  private async open() {
    this.opening = true;
    const change = this.view.set.bind(this.view);
    try {
      this.settings = (await core.data<{ settings: Settings }>("effective", { value: this.host })).settings;
      this.style();
      const decoded = await core.openTerminal(
        { host_id: this.hostId, cols: this.term.cols, rows: this.term.rows, ...this.options },
        {
          output: (d) => this.term.write(d, () => this.link?.drawn(d.length)),
          state: (state) => this.changed(state),
          shell: (e) => this.shell(e),
          passwordPrompt: (passwordPrompt) => change({ passwordPrompt }),
          step: (s) => change((v) => ({ steps: [...v.steps, s] })),
          banner: (banner) => change({ banner }),
        },
        (question, settled) =>
          new Promise((resolve) => {
            const done = (a: unknown) => (change({ question: null }), resolve(a));
            settled.addEventListener("abort", () => done(null));
            change({ question: { question, done } });
            tabs.set({});
          }),
      );
      this.link = decoded;
      if (this.closed) return void this.link.close();
      void this.link.resize(this.term.cols, this.term.rows);
      change({ recording: await this.link.isRecording() });
    } catch (e) {
      change({ state: { type: "failed", reason: e instanceof Error ? e.message : String(e) } });
    }
  }
  private changed(state: SessionState) {
    this.view.set({ state, ...(state.type === "connecting" ? { steps: [] } : {}), ...(state.type !== "connected" ? { suggestions: [], running: null, passwordPrompt: false } : {}) });
    if (state.type === "connected") void refreshRecent();
    if (state.type === "ended" && state.code === 0) close(this);
    tabs.set({});
  }
  private shell(e: ShellEvent) {
    const change = this.view.set.bind(this.view);
    if (e.type === "title") change({ title: e.value });
    else if (e.type === "directory") change({ directory: e.value });
    else if (e.type === "command_start") change({ running: e.value ?? "", suggestions: [] });
    else if (e.type === "command_end") {
      const { running } = this.view.value;
      change({ running: null, lastExit: e.value, progress: null });
      if (running) this.finished(running, e.value);
    } else if (e.type === "progress") change({ progress: e.value });
    else if (e.type === "notification" && !this.visible) toast(`${this.name}: ${e.value.title || e.value.body}`, { action: { label: "Show", run: () => showSession(this) } });
    else if (e.type === "prompt_start") change({ running: null });
  }
  private started = 0;
  private finished(command: string, code: number | null) {
    const long = Date.now() - this.started > 10_000;
    if (!long || this.visible || !preferences.value.notifyWhenDone) return;
    toast(`${this.name}: ${command.slice(0, 60)} ${code ? "failed" : "finished"}`, { kind: code ? "bad" : "ok", action: { label: "Show", run: () => showSession(this) } });
  }
  get visible() {
    const t = activeTab();
    return !document.hidden && place.value.view === "session" && !!t && leaves(t.tree).includes(this);
  }
  reconnect() {
    if (!this.link) {
      this.opening = false;
      this.view.set({ state: { type: "connecting", attempt: 0 }, steps: [] });
      void this.open();
    } else void this.link.reconnect();
  }
  async check() {
    if (this.connected) await this.link?.check();
  }
  end() {
    this.closed = true;
    this.view.value.question?.done(null);
    void this.link?.close();
    this.hide();
    this.term.dispose();
  }

  private typed(data: string) {
    const { control, alt } = this.view.value;
    if ((control || alt) && data.length === 1) {
      if (control) data = String.fromCharCode(data.toUpperCase().charCodeAt(0) & 31);
      if (alt) data = "\x1b" + data;
      this.view.set({ control: false, alt: false });
    }
    // Answers of the terminal to a program's question go to that program only.
    const answer = /^\x1b(\[[?>=]?[\d;]*[cnRty]|\[\?[\d;]+\$y|\]|P|\[[IO]$)/.test(data);
    const tab = tabOf(this);
    if (!answer && tab?.broadcast) for (const s of leaves(tab.tree)) s.send(data);
    else this.send(data);
    if (!answer) this.suggest();
  }
  send(data: string) {
    if (data.includes("\r")) this.started = Date.now();
    this.link?.write(data);
  }
  press(data: string) {
    this.term.input(data);
  }
  /** Several lines arrive as one piece, so the shell does not run each by itself. */
  paste(text: string) {
    this.term.paste(text);
  }
  async pasteFromClipboard() {
    try {
      this.pasteCarefully(android ? android.clipboard() : await navigator.clipboard.readText());
    } catch {
      toast(`The browser did not allow pasting. Use ${isMac ? "⌘V" : "Ctrl+V"} instead.`, { kind: "bad" });
    }
  }
  async pasteCarefully(text: string) {
    if (!text) return;
    const lines = text.trimEnd().split("\n").length;
    if (lines > 1 && !this.term.modes.bracketedPasteMode && preferences.value.confirmMultilinePaste) {
      const yes = await confirm({ title: `Paste ${lines} lines?`, text: "This program runs every line as soon as it arrives.", action: "Paste" });
      if (!yes) return this.focus();
    }
    this.paste(text);
    this.focus();
  }
  insert(command: string, run: boolean) {
    const text = command.replace(/^\n+|\n+$/g, "");
    if (text.includes("\n")) this.paste(text);
    else this.term.input(text);
    if (run) this.term.input("\r");
    this.focus();
  }
  /** Takes over what the server's own shell remembers. Returns how many commands were new. */
  async importHistory(): Promise<number> {
    return (await this.link?.importHistory()) ?? 0;
  }
  typePassword() {
    void this.link?.typePassword().then((ok) => ok || toast("No password is saved for this host."));
    this.focus();
  }
  async upload(files: File[]) {
    for (const f of files) {
      const path = await attempt((async () => this.link?.upload(f.name || "pasted.png", new Uint8Array(await f.arrayBuffer())))());
      if (path) this.paste(/^[\w@%+=:,./-]+$/.test(path) ? path + " " : `'${path.replaceAll("'", `'\\''`)}' `);
    }
    this.focus();
  }
  async record() {
    const on = !this.view.value.recording;
    await attempt(this.link!.record(on));
    this.view.set({ recording: on });
    toast(on ? "This session is saved in the logs" : "The rest of this session is not saved in the logs", { kind: "ok" });
  }

  private suggest() {
    clearTimeout(this.asking);
    const p = preferences.value;
    if (!p.suggestions || !p.suggestWhileTyping || !this.connected) return;
    this.asking = setTimeout(() => this.findSuggestions(), 60);
  }
  async findSuggestions() {
    const found = (await this.link?.suggestions().catch(() => [])) ?? [];
    this.view.set({ suggestions: found.slice(0, 8), chosen: -1 });
  }
  accept(i: number, run = false) {
    const s = this.view.value.suggestions[i];
    if (s) void this.link?.accept(s, run);
    this.view.set({ suggestions: [], chosen: -1 });
    this.focus();
    this.suggest();
  }

  private key(e: KeyboardEvent): boolean {
    if (e.type !== "keydown") return true;
    const { suggestions, chosen } = this.view.value;
    if (suggestions.length && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const take = () => (e.preventDefault(), false);
      if (e.key === "ArrowDown") return this.view.set({ chosen: (chosen + 1) % suggestions.length }), take();
      if (e.key === "ArrowUp" && chosen >= 0) return this.view.set({ chosen: chosen - 1 }), take();
      if (chosen >= 0 && (e.key === "Tab" || e.key === "Enter")) return this.accept(chosen), take();
      if (e.key === "Escape") return this.view.set({ suggestions: [], chosen: -1 }), take();
      if (e.key === "Enter" || e.key === "Tab") this.view.set({ suggestions: [], chosen: -1 });
    }
    // On a Mac, copying and pasting never collide with what programs use.
    if (!isMac && e.ctrlKey && e.shiftKey && !e.altKey) {
      if (e.code === "KeyC" && this.term.hasSelection()) {
        e.preventDefault();
        void navigator.clipboard.writeText(this.term.getSelection());
        return false;
      }
      if (e.code === "KeyV") return e.preventDefault(), void this.pasteFromClipboard(), false;
    }
    return !isShortcut(e);
  }
  private rang() {
    const { bell } = preferences.value;
    if (!this.visible) this.view.set({ bell: true });
    if (bell === "flash" || bell === "both") this.element.animate([{ filter: "brightness(1.5)" }, { filter: "none" }], 140);
    if (bell === "sound" || bell === "both") beep();
  }
  private scrolled() {
    const b = this.term.buffer.active;
    const back = b.viewportY < b.baseY;
    if (back !== this.view.value.back) this.view.set({ back });
  }
}
let audio: AudioContext | undefined;
function beep() {
  audio ??= new AudioContext();
  const [o, g] = [audio.createOscillator(), audio.createGain()];
  o.frequency.value = 660;
  g.gain.setValueAtTime(0.08, audio.currentTime);
  g.gain.exponentialRampToValueAtTime(0.0001, audio.currentTime + 0.12);
  o.connect(g).connect(audio.destination);
  o.start();
  o.stop(audio.currentTime + 0.12);
}

export interface Tab { id: number; tree: Tree<Session>; active: Session; broadcast: boolean; zoomed: boolean; name?: string; color?: string }
export const tabs = new Store<{ all: Tab[]; active: number }>({ all: [], active: 0 });
export type Section = "hosts" | "dashboard" | "monitor" | "machines" | "files" | "forwarding" | "snippets" | "keys" | "logs" | "settings";
export const place = new Store<{ view: "section" | "session"; section: Section; panel: "snippets" | "history" | null }>({ view: "section", section: "hosts", panel: null });

/** Blue, green, orange, purple, cyan, yellow. Red comes last: it looks like something went wrong. */
const paints = ["#6FB2EE", "#5DC98F", "#EE9A5A", "#B594EA", "#4FC3DC", "#E3BE4F", "#EF7681"];
function paint(fresh: Session[]) {
  const used = tabs.value.all.flatMap((t) => leaves(t.tree).filter((s) => !fresh.includes(s)).map((s) => t.color ?? s.color));
  for (const s of fresh) {
    const count = (c: string) => used.filter((u) => u === c).length;
    s.paint = paints.reduce((best, c) => (count(c) < count(best) ? c : best));
    used.push(s.color);
  }
}
export const colorOf = (t: Tab) => t.color ?? leaves(t.tree)[0].color;
export const activeTab = () => tabs.value.all.find((t) => t.id === tabs.value.active);
export const tabOf = (s: Session) => tabs.value.all.find((t) => leaves(t.tree).includes(s));
export const sessions = () => tabs.value.all.flatMap((t) => leaves(t.tree));
export const activeSession = () => (place.value.view === "session" ? activeTab()?.active : undefined);

export function go(section: Section) {
  place.set({ view: "section", section });
}
export function change(id: number, c: Partial<Tab>) {
  tabs.set((t) => ({ all: t.all.map((x) => (x.id === id ? { ...x, ...c } : x)) }));
  remember();
}
export function showTab(id: number) {
  tabs.set({ active: id });
  place.set({ view: "session" });
  const t = activeTab();
  t?.active.view.set({ bell: false });
  requestAnimationFrame(() => t?.active.focus());
}
export function showSession(s: Session) {
  const t = tabOf(s);
  if (!t) return;
  change(t.id, { active: s });
  showTab(t.id);
}
function add(tree: Tree<Session>, more: Partial<Tab> = {}, show = true) {
  paint(leaves(tree));
  const tab: Tab = { id: ++last, tree, active: leaves(tree)[0], broadcast: false, zoomed: false, ...more };
  tabs.set((t) => ({ all: [...t.all, tab] }));
  if (show) showTab(tab.id);
  remember();
}
/** A saved host, or this computer. Nothing if there is no such host, or no shell here. */
const hostOf = (id: string | null) => (id ? find("host", id)?.value : here.value.now?.shell ? thisComputer : undefined);
export function connect(id: string | null, options: OpenOptions = {}) {
  const h = hostOf(id);
  if (h) whenLoaded(() => add({ leaf: new Session(id, h, options) }));
}
/** `user@address:port`, without saving the host first: it is found or added. */
export async function connectTo(text: string) {
  const a = parseAddress(text);
  if (!a) return;
  const same = library.value.host.find((h) => h.value.address === a.address && (h.value.port ?? 22) === a.port && (!a.username || h.value.username === a.username));
  if (same) return connect(same.id);
  try {
    const id = await core.create("host", { label: "", address: a.address, port: a.port === 22 ? null : a.port, username: a.username || null });
    const h = await core.get("host", id);
    library.set((l) => ({ host: l.host.some((x) => x.id === id) ? l.host : [...l.host, h!] }));
    connect(id);
  } catch (e) {
    report(e);
  }
}
export function parseAddress(text: string): { username: string; address: string; port: number } | null {
  const m = text.trim().replace(/^ssh:\/\/|^ssh\s+/, "").match(/^(?:([^\s@]+)@)?(\[[0-9a-f:]+\]|[^\s:@/]+|[0-9a-f:]{3,})(?::(\d{1,5})|\s+-p\s*(\d{1,5}))?$/i);
  if (!m) return null;
  const port = Number(m[3] ?? m[4] ?? 22);
  const address = m[2].replace(/^\[|\]$/g, "");
  if (port < 1 || port > 65535 || !(m[1] || /[.:]/.test(address) || address === "localhost")) return null;
  return { username: m[1] ?? "", address, port };
}
export function split(axis: "row" | "column", hostId?: string) {
  const t = activeTab();
  if (!t) return;
  const from = t.active;
  const h = hostId ? find("host", hostId) : { id: from.hostId, value: from.host };
  if (!h) return;
  const s = new Session(h.id, h.value, hostId ? {} : { directory: from.view.value.directory ?? undefined });
  paint([s]);
  change(t.id, { tree: insert(t.tree, s, from, axis), active: s, zoomed: false });
  requestAnimationFrame(() => s.focus());
}
export function close(s: Session) {
  const t = tabOf(s);
  if (!t) return;
  s.end();
  const tree = remove(t.tree, s);
  if (tree) {
    const active = t.active === s ? leaves(tree)[0] : t.active;
    change(t.id, { tree, active, zoomed: false });
    if (t.id === tabs.value.active) requestAnimationFrame(() => active.focus());
    return;
  }
  const at = tabs.value.all.indexOf(t);
  const all = tabs.value.all.filter((x) => x !== t);
  const next = all[Math.min(at, all.length - 1)];
  tabs.set({ all, active: t.id === tabs.value.active ? (next?.id ?? 0) : tabs.value.active });
  if (!all.length) place.set({ view: "section" });
  remember();
}
export async function askToClose(list: Session[]) {
  const busy = list.filter((s) => s.connected && s.view.value.running);
  if (busy.length && preferences.value.confirmClose) {
    const what = busy.length === 1 ? `“${busy[0].view.value.running || "A program"}” is still running on ${busy[0].name}.` : `Programs are still running in ${busy.length} panes.`;
    if (!(await confirm({ title: "Close the terminal?", text: what + " It ends when you close this.", action: "Close", danger: true }))) return;
  }
  list.forEach(close);
}
export function moveTab(id: number, before: number | null) {
  tabs.set((t) => {
    const tab = t.all.find((x) => x.id === id)!;
    const rest = t.all.filter((x) => x.id !== id);
    const at = before === null ? rest.length : rest.findIndex((x) => x.id === before);
    return { all: [...rest.slice(0, at), tab, ...rest.slice(at)] };
  });
  remember();
}

interface Kept { tree: Tree<{ host: string | null; directory: string | null }>; name?: string; color?: string }
function remember() {
  const kept: Kept[] = tabs.value.all.map((t) => ({ tree: map(t.tree, (s) => ({ host: s.hostId, directory: s.view.value.directory })), name: t.name, color: t.color }));
  sessionStorage.setItem("tabs", JSON.stringify(kept));
}
window.addEventListener("pagehide", remember);
export function restore() {
  const kept: Kept[] = JSON.parse(sessionStorage.getItem("tabs") ?? "[]");
  if (!preferences.value.restoreTabs || tabs.value.all.length) return;
  for (const k of kept) openLayout(k.tree, k.name, { color: k.color });
}
export function openLayout(tree: Kept["tree"], name?: string, more: Partial<Tab> = {}) {
  const known = (t: Kept["tree"]): Kept["tree"] | null => {
    if ("leaf" in t) return hostOf(t.leaf.host) ? t : null;
    const [a, b] = [known(t.a), known(t.b)];
    return a && b ? { ...t, a, b } : (a ?? b);
  };
  const good = known(tree);
  if (good) whenLoaded(() => add(map(good, (l) => new Session(l.host, hostOf(l.host)!, { directory: l.directory ?? undefined })), { name, ...more }));
}

for (const s of [preferences, look]) s.subscribe(() => sessions().forEach((x) => x.style()));
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) core.active(), sessions().forEach((s) => void s.check());
});
for (const e of ["pointerdown", "keydown"]) {
  let told = 0;
  window.addEventListener(e, () => {
    if (Date.now() - told > 20_000) (told = Date.now()), core.active();
  }, { capture: true, passive: true });
}

export interface Shortcut { name: string; mac: string; other: string; run: () => void; needsSession?: boolean }
const inTab = (f: (t: Tab) => void) => () => { const t = activeTab(); if (t && place.value.view === "session") f(t); };
const step = (by: number) => () => {
  const { all, active } = tabs.value;
  if (all.length) showTab(all[(all.findIndex((t) => t.id === active) + by + all.length) % all.length].id);
};
const toward = (d: "left" | "right" | "up" | "down") => inTab((t) => {
  const s = neighbour(t.tree, t.active, d);
  if (s) change(t.id, { active: s }), s.focus();
});
export const shortcuts: Shortcut[] = [
  { name: "Search everything", mac: "Meta+KeyK", other: "Ctrl+Shift+KeyK", run: () => vault.value.ready && overlay.set((o) => ({ palette: !o.palette })) },
  { name: "Split right", mac: "Meta+KeyD", other: "Ctrl+Shift+KeyD", run: inTab(() => split("row")), needsSession: true },
  { name: "Split down", mac: "Meta+Shift+KeyD", other: "Ctrl+Shift+KeyE", run: inTab(() => split("column")), needsSession: true },
  { name: "Find in terminal", mac: "Meta+KeyF", other: "Ctrl+Shift+KeyF", run: inTab((t) => t.active.view.set((v) => ({ searching: !v.searching }))), needsSession: true },
  { name: "Close pane", mac: "Ctrl+Shift+KeyX", other: "Ctrl+Shift+KeyX", run: inTab((t) => void askToClose([t.active])), needsSession: true },
  { name: "One pane at a time", mac: "Meta+Shift+Enter", other: "Ctrl+Shift+Enter", run: inTab((t) => change(t.id, { zoomed: !t.zoomed })), needsSession: true },
  { name: "Type in all panes", mac: "Meta+Shift+KeyI", other: "Ctrl+Shift+KeyU", run: inTab((t) => change(t.id, { broadcast: !t.broadcast })), needsSession: true },
  { name: "Snippets beside the terminal", mac: "Meta+Shift+KeyS", other: "Ctrl+Shift+KeyS", run: inTab(() => place.set((p) => ({ panel: p.panel === "snippets" ? null : "snippets" }))), needsSession: true },
  { name: "Suggestions", mac: "Ctrl+Space", other: "Ctrl+Space", run: inTab((t) => void t.active.findSuggestions()), needsSession: true },
  { name: "Next tab", mac: "Meta+Alt+ArrowRight", other: "Ctrl+Shift+ArrowRight", run: step(1), needsSession: true },
  { name: "Previous tab", mac: "Meta+Alt+ArrowLeft", other: "Ctrl+Shift+ArrowLeft", run: step(-1), needsSession: true },
  { name: "Pane to the left", mac: "Ctrl+Meta+ArrowLeft", other: "Alt+Shift+ArrowLeft", run: toward("left"), needsSession: true },
  { name: "Pane to the right", mac: "Ctrl+Meta+ArrowRight", other: "Alt+Shift+ArrowRight", run: toward("right"), needsSession: true },
  { name: "Pane above", mac: "Ctrl+Meta+ArrowUp", other: "Alt+Shift+ArrowUp", run: toward("up"), needsSession: true },
  { name: "Pane below", mac: "Ctrl+Meta+ArrowDown", other: "Alt+Shift+ArrowDown", run: toward("down"), needsSession: true },
];
const pressed = (e: KeyboardEvent) => [e.ctrlKey && "Ctrl", e.metaKey && "Meta", e.altKey && "Alt", e.shiftKey && "Shift", e.code].filter(Boolean).join("+");
function isShortcut(e: KeyboardEvent) {
  const k = pressed(e);
  return shortcuts.some((s) => (isMac ? s.mac : s.other) === k);
}
export function shortcutText(s: Shortcut) {
  const parts = (isMac ? s.mac : s.other).split("+").map((p) => p.replace(/^Key/, ""));
  const mac: Record<string, string> = { Meta: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧" };
  const arrows: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Enter: "↵" };
  const all = parts.map((p) => arrows[p] ?? (isMac ? (mac[p] ?? p) : p));
  return all.join(isMac ? "" : "+");
}
window.addEventListener("keydown", (e) => {
  const k = pressed(e);
  // Outside of a terminal the shorter form is free on every system.
  const inTerminal = (e.target as HTMLElement)?.closest?.(".terminal");
  const s = shortcuts.find((s) => (isMac ? s.mac : s.other) === k) ?? (!inTerminal && k === "Ctrl+KeyK" ? shortcuts[0] : undefined);
  if (s && !document.querySelector("dialog[open]:not(.palette)") && (!s.needsSession || activeSession())) {
    e.preventDefault();
    s.run();
  }
});
window.addEventListener("beforeunload", (e) => {
  if (preferences.value.confirmClose && sessions().some((s) => s.connected && s.view.value.running)) e.preventDefault();
});
