// All tabs share this worker, so they share one vault and one login per server, and a redraw never slows a connection.

import init, { Engine, new_key, unwrap_key, wrap_key } from "../core/pkg/core_web.js";
import wasm from "../core/pkg/core_web_bg.wasm?url";
import type { Place, ToPage, ToWorker, TransferRequest } from "../core/protocol";
import type { TerminalOptions, VaultStatus } from "../core/types";
import { Download, Folder, Upload, type Outside, type PageFiles } from "./outside";
import { browserName } from "../core/hub";
import { Sync } from "./sync";
import { clear, keepForDevice, load, openForDevice, store, type Saved } from "./storage";

interface Port {
  post(m: ToPage, transfer?: Transferable[]): void;
  /** Terminals, open files and transfers that end with the tab. */
  owns: Set<number>;
}
const ports = new Set<Port>();
const owner = new Map<number, Port>();
let latest: Port | null = null;
let lastId = 0;

let engine: Engine | null = null;
let saved: Saved = {};
let key: Uint8Array | null = null;
const status: VaultStatus = { state: "loading", password: false, lockAfter: 0 };

const everyone = (m: ToPage) => ports.forEach((p) => p.post(m));
function setState(state: VaultStatus["state"]) {
  status.state = state;
  status.password = !!saved.password;
  status.lockAfter = saved.lockAfter ?? 0;
  everyone({ t: "event", kind: "vault", id: 0, value: { ...status } });
}
function fail(name: string, message: string): never {
  const e = new Error(message);
  e.name = name;
  throw e;
}

// After a crash of the core its memory cannot be trusted; the explanation is on the console just before.
let lastWords = "";
const log = console.error;
console.error = (...a: unknown[]) => {
  if (String(a[0]).includes("panicked at")) lastWords = String(a[0]).split("\nStack:")[0];
  log(...a);
};
function crashed(e: unknown) {
  engine = null;
  status.problem = lastWords || String((e as Error)?.message ?? e);
  setState("broken");
}
self.addEventListener("error", (e) => e.error instanceof WebAssembly.RuntimeError && crashed(e.error));
self.addEventListener("unhandledrejection", (e) => e.reason instanceof WebAssembly.RuntimeError && crashed(e.reason));

/** Output on its way to the screen, by terminal. Too much of it, and the server has to wait. */
const undrawn = new Map<number, number>();
const MUCH = 1 << 20;
const LITTLE = 1 << 18;

let lastQuestion = 0;
const questions = new Map<number, { port: Port; answer: (v: string | null) => void }>();

const page = {
  event(kind: string, id: number, json: string) {
    const m: ToPage = { t: "event", kind, id, value: JSON.parse(json) };
    if (id) owner.get(id)?.post(m);
    else everyone(m);
  },
  output(id: number, data: Uint8Array) {
    const port = owner.get(id);
    if (!port) return;
    const n = (undrawn.get(id) ?? 0) + data.length;
    undrawn.set(id, n);
    if (n > MUCH) engine?.terminal_hold(id, true);
    port.post({ t: "output", id, data }, [data.buffer]);
  },
  ask(id: number, json: string): Promise<string | null> {
    // One without an owner is about the device: whoever sits at it answers.
    const port = owner.get(id) ?? (id ? undefined : latest && ports.has(latest) ? latest : [...ports][0]);
    if (!port) return Promise.resolve(null);
    const q = ++lastQuestion;
    return new Promise((answer) => {
      questions.set(q, { port, answer });
      port.post({ t: "ask", q, id, value: JSON.parse(json) });
    });
  },
};

function drawn(id: number, bytes: number) {
  const before = undrawn.get(id) ?? 0;
  const n = Math.max(0, before - bytes);
  undrawn.set(id, n);
  if (before > LITTLE && n <= LITTLE) engine?.terminal_hold(id, false);
}

const ready = (async () => {
  // Two workers writing one vault would lose changes: only the holder of this lock may.
  await new Promise<void>((resolve) => {
    const hold = () => (resolve(), new Promise<never>(() => {}));
    navigator.locks.request("vault", { ifAvailable: true }, (l) => {
      if (l) return hold();
      setState("busy");
      void navigator.locks.request("vault", hold);
    });
  });
  await init({ module_or_path: wasm });
  saved = await load();
  if (!saved.password && !saved.device) return setState("new");
  const d = saved.device;
  if (d && (d.until === 0 || d.until > Date.now())) {
    try {
      return start(await openForDevice(d));
    } catch (e) {
      if (!saved.password) throw e;
    }
  }
  setState("locked");
})().catch((e) => {
  console.error(e);
  status.problem = String(e?.message ?? e);
  setState("broken");
});

const relay = () => location.origin.replace(/^http/, "ws") + "/api/relay";

function start(k: Uint8Array) {
  if (!engine) {
    engine = new Engine(page as never, relay(), k, saved.snapshot);
    written = saved.snapshot ? engine.revision() : -1;
  }
  key = k;
  used = Date.now();
  setState("open");
  sync.open().catch(console.error);
  everyone({ t: "event", kind: "changed", id: 0, value: null });
}

const sync = new Sync(
  () => (status.state === "open" ? engine : null),
  () => used,
  () => everyone({ t: "event", kind: "sync", id: 0, value: sync.status }),
  () => save(),
  (list) => everyone({ t: "event", kind: "arrivals", id: 0, value: list }),
  browserName(),
);

let written = -1;
let writing: Promise<void> = Promise.resolve();
/** Saves if there is something new. Resolves when it is safely stored. */
function save(): Promise<void> {
  if (engine && engine.revision() !== written) {
    written = engine.revision();
    sync.changed().catch(console.error);
    const snapshot = engine.save();
    saved.snapshot = snapshot;
    writing = writing
      .then(() => store({ snapshot }))
      .catch((e) => {
        written = -1;
        everyone({ t: "event", kind: "save_failed", id: 0, value: String(e.message ?? e) });
      });
  }
  return writing;
}

const changes = new Set(["save", "update", "delete", "copy", "move", "set_preference", "set_local", "set_keeps_logs", "clear_commands"]);

let used = Date.now();
let extended = 0;
async function keepUnlocked() {
  if (!key || status.state !== "open") return;
  const until = saved.password && saved.lockAfter ? Date.now() + saved.lockAfter * 60_000 : 0;
  extended = Date.now();
  saved.device = await keepForDevice(key, until);
}
const noKeyring = () => fail("failed", "This computer has no keyring to keep the vault's key in, so the vault needs a password. Choose one, or install GNOME Keyring or KWallet and start again.");
setInterval(() => {
  if (status.state !== "open") return;
  void save();
  if (!saved.password || !saved.lockAfter) return;
  const now = Date.now();
  if (now - used > saved.lockAfter * 60_000) void lock();
  else if (used > extended && now - extended > 30_000) void keepUnlocked();
}, 400);

async function lock() {
  if (!saved.password || status.state !== "open") return;
  await save();
  saved.device = undefined;
  await store({ device: undefined });
  key = null;
  setState("locked");
  await sync.close();
  // Terminals go on behind the lock; without any, nothing readable stays in memory.
  if (!key && ![...owner.keys()].some((id) => terminals.has(id) || tunnels.has(id))) {
    engine?.free();
    engine = null;
  }
}

const terminals = new Set<number>();
const tunnels = new Set<number>();
function own(port: Port): number {
  const id = ++lastId;
  port.owns.add(id);
  owner.set(id, port);
  return id;
}
function disown(id: number) {
  owner.get(id)?.owns.delete(id);
  owner.delete(id);
  terminals.delete(id);
  tunnels.delete(id);
  undrawn.delete(id);
}
function core(): Engine {
  if (status.state !== "open" || !engine) fail("locked", "The vault is locked.");
  return engine;
}
const parsed = async (json: string | Promise<string>) => JSON.parse(await json);

function side(o: Outside): PageFiles {
  if (o.type === "files") return new Upload(o.items);
  if (o.type === "folder") return new Folder(o.handle);
  return new Download(o.folder);
}

const free: Record<string, (port: Port, ...a: any[]) => unknown> = {
  status: () => ({ ...status }),
  syncStatus: () => sync.status,
  browserIs: (_, label: string) => sync.named(label),
  async create(_, password: string | null, lockAfter: number) {
    if (status.state !== "new") fail("failed", "There already is a vault in this browser.");
    const k = new_key();
    if (!password && !(saved.device = await keepForDevice(k, 0))) noKeyring();
    saved = { ...saved, lockAfter, password: password ? wrap_key(password, k) : undefined };
    start(k);
    await store({ lockAfter: saved.lockAfter, password: saved.password });
    await keepUnlocked();
    await save();
  },
  async unlock(_, password: string) {
    if (!saved.password) return;
    const k = unwrap_key(password, saved.password);
    start(k);
    await keepUnlocked();
  },
  lock: () => lock(),
  async erase() {
    setState("loading");
    await sync.close();
    engine?.free();
    engine = key = null;
    terminals.clear();
    tunnels.clear();
    await writing;
    await clear();
    saved = {};
    written = -1;
    setState("new");
  },
};

const calls: Record<string, (port: Port, ...a: any[]) => unknown> = {
  async setPassword(_, old: string | null, password: string | null) {
    if (saved.password) unwrap_key(old ?? "", saved.password);
    core();
    if (!password && !(saved.device = await keepForDevice(key!, 0))) noKeyring();
    saved.password = password ? wrap_key(password, key!) : undefined;
    await store({ password: saved.password });
    await keepUnlocked();
    setState("open");
  },
  async setLockAfter(_, minutes: number) {
    core();
    saved.lockAfter = minutes;
    await store({ lockAfter: minutes });
    await keepUnlocked();
    setState("open");
  },
  async data(_, op: string, args: unknown) {
    const value = JSON.parse(core().data(op, JSON.stringify(args ?? {})));
    // Answered only when it is safe: the page may close right after.
    if (changes.has(op)) await save();
    return value;
  },
  save: () => (core(), save()),
  sync: (_, op: string, args: object) => sync.call(op, args ?? {}),
  syncNow: () => sync.round(),

  openTerminal(port, options: TerminalOptions) {
    const id = own(port);
    try {
      core().open_terminal(id, JSON.stringify(options));
      terminals.add(id);
      return id;
    } catch (e) {
      disown(id);
      throw e;
    }
  },
  openLocal(port, options: object) {
    const id = own(port);
    try {
      core().open_local_terminal(id, JSON.stringify(options));
      terminals.add(id);
      return id;
    } catch (e) {
      disown(id);
      throw e;
    }
  },
  resize: (_, id: number, cols: number, rows: number) => core().terminal_resize(id, cols, rows),
  reconnect: (_, id: number) => core().terminal_reconnect(id),
  closeTerminal(_, id: number) {
    engine?.terminal_close(id);
    disown(id);
  },
  directory: (_, id: number) => core().terminal_directory(id),
  typePassword: (_, id: number) => core().terminal_type_password(id),
  check: (_, id: number) => core().terminal_check(id),
  importHistory: (_, id: number) => core().terminal_import_history(id),
  checkLeaks: () => parsed(core().check_leaks()),
  suggestions: (_, id: number) => parsed(core().terminal_suggestions(id)),
  accept: (_, id: number, s: unknown, run: boolean) => core().terminal_accept(id, JSON.stringify(s), run),
  upload: (_, id: number, name: string, data: Uint8Array) => core().terminal_upload(id, name, data),
  record: (_, id: number, on: boolean) => core().terminal_record(id, on),
  isRecording: (_, id: number) => core().terminal_is_recording(id),

  startTunnel(port, id: number, rule: string) {
    if (owner.get(id) !== port) fail("failed", "This port forwarding is closed.");
    core().start_tunnel(id, rule);
    tunnels.add(id);
  },
  stopTunnel(_, id: number) {
    engine?.stop_tunnel(id);
    disown(id);
  },
  tunnelStats: (_, id: number) => JSON.parse(core().tunnel_stats(id) ?? "null"),

  /** An id to ask questions under, for work without a terminal. */
  task: (port) => own(port),
  endTask: (_, id: number) => disown(id),
  runCommand: (_, id: number, host: string, command: string) => parsed(core().run_command(id, host, command)),
  installKey: (_, id: number, keyId: string, host: string) => core().install_key(id, keyId, host),

  async openFiles(port, id: number, host: string, asRoot: boolean) {
    if (owner.get(id) !== port) fail("failed", "These files are closed.");
    return core().open_files(id, host, asRoot);
  },
  closeFiles(_, id: number) {
    engine?.close_files(id);
    disown(id);
  },
  files: (_, id: number, op: string, args: unknown) => parsed(core().files(id, op, JSON.stringify(args))),
  readFile: (_, id: number, path: string, limit: number) => core().read_file(id, path, limit),
  writeFile: (_, id: number, path: string, data: Uint8Array) => core().write_file(id, path, data),
  async transfer(_, id: number, { from, to, conflict }: TransferRequest) {
    const outside = [from, to].map((p) => ("outside" in p ? side(p.outside) : null)).find(Boolean) ?? undefined;
    const files = (p: Place) => ("files" in p ? p.files : undefined);
    const path = (p: Place, other: Place) => {
      if ("files" in p) return p.path;
      if (p.outside.type === "files") return p.outside.root;
      return "path" in other ? (other.path.split("/").filter(Boolean).pop() ?? "files") : "files";
    };
    try {
      const report = JSON.parse(await core().transfer(id, files(from), path(from, to), files(to), path(to, from), conflict, outside as never));
      return { report, blob: outside instanceof Download ? outside.result() : null };
    } finally {
      if (outside instanceof Folder) await outside.discard();
    }
  },
  transferControl: (_, id: number, what: string) => engine?.transfer_control(id, what),

  inspect(port, host: string) {
    const id = own(port);
    core().inspect(id, host);
    return id;
  },
  closeInspector(_, id: number) {
    engine?.close_inspector(id);
    disown(id);
  },
  sample: (_, id: number, seconds: number | null) => core().sample(id, seconds ?? undefined),
  sampleAgain: (_, id: number) => core().sample_again(id),
  inspectorDo: (_, id: number, op: object) => parsed(core().inspector_do(id, JSON.stringify(op))),
  installHub: (_, id: number, program: Uint8Array) => parsed(core().install_hub(id, program)),
  hubBuild: (_, program: Uint8Array) => core().hub_build(program),
  openDoor(port, host: string, to: number) {
    const id = own(port);
    core().open_door(id, host, to);
    return id;
  },
  async closeDoor(_, id: number) {
    await engine?.close_door(id);
    disown(id);
  },
  async askDoor(_, id: number, request: object, body: Uint8Array) {
    const [status, headers, answer] = await core().ask_door(id, JSON.stringify(request), body);
    return { status, headers: JSON.parse(headers), body: answer };
  },
  followLog(port, id: number, source: unknown, lines: number) {
    const log = own(port);
    try {
      core().follow_log(id, log, JSON.stringify(source), lines);
      return log;
    } catch (e) {
      disown(log);
      throw e;
    }
  },
  closeLog(_, log: number) {
    engine?.close_log(log);
    disown(log);
  },

  importPreview: (_, vault: string, files: Map<string, Uint8Array>, password?: string) => JSON.parse(core().import_preview(vault, files, password)),
  importTermius: (_, vault: string, key: string, files: Map<string, Uint8Array>) => JSON.parse(core().import_termius(vault, key, files)),
  exportFiles(_, vault: string, format: string, secrets: boolean, password: string) {
    if (secrets && saved.password) unwrap_key(password, saved.password);
    const [name, data] = core().export_files(vault, format, secrets);
    return { name, data };
  },
  suggestCommand: (_, key: string, request: string, context: object) => parsed(core().suggest_command(key, request, JSON.stringify(context))),
  explainOutput: (_, key: string, question: string, context: object) => core().explain_output(key, question, JSON.stringify(context)),
  async refreshCloud(_, account: string) {
    const found = await parsed(core().refresh_cloud(account));
    await save();
    return found;
  },
  async importFinish(_, vault: string) {
    core().import_finish(vault);
    await save();
  },
  exportBackup: (_, vaults: string[], passphrase: string, logs: boolean) => core().export_backup(vaults, passphrase, logs),
  async restoreBackup(_, vault: string, file: Uint8Array, passphrase: string) {
    const count = core().restore_backup(vault, file, passphrase);
    await save();
    return count;
  },
  readLog: (_, vault: string, id: string) => core().read_log(vault, id),
};

function gone(port: Port) {
  ports.delete(port);
  for (const id of [...port.owns]) {
    if (terminals.has(id)) engine?.terminal_close(id);
    if (tunnels.has(id)) engine?.stop_tunnel(id);
    void engine?.close_door(id);
    engine?.close_files(id);
    engine?.close_inspector(id);
    engine?.close_log(id);
    engine?.transfer_control(id, "cancel");
    disown(id);
  }
  for (const [q, { port: p, answer }] of questions) {
    if (p === port) {
      questions.delete(q);
      answer(null);
    }
  }
  void save();
}

async function call(port: Port, m: Extract<ToWorker, { t: "call" }>) {
  try {
    await ready;
    const work = free[m.method] ?? calls[m.method];
    if (!work) fail("failed", `unknown call ${m.method}`);
    if (!(m.method in free)) core();
    const value = await work(port, ...m.args);
    port.post({ t: "result", n: m.n, value });
  } catch (e) {
    const { name = "failed", message = String(e) } = (e ?? {}) as Error;
    if (name === "RuntimeError") {
      crashed(e);
    }
    port.post({ t: "error", n: m.n, name, message });
  }
}

function attach(target: MessagePort | DedicatedWorkerGlobalScope) {
  const port: Port = { post: (m, transfer) => target.postMessage(m, transfer ?? []), owns: new Set() };
  ports.add(port);
  target.onmessage = ({ data: m }: MessageEvent<ToWorker>) => {
    switch (m.t) {
      case "hello":
        // Granted when the page is gone, however it went.
        void navigator.locks.request(m.page, () => gone(port));
        port.post({ t: "event", kind: "vault", id: 0, value: { ...status } });
        break;
      case "call":
        latest = port;
        used = Date.now();
        void call(port, m);
        break;
      case "answer": {
        const q = questions.get(m.q);
        questions.delete(m.q);
        q?.answer(m.value);
        break;
      }
      case "input":
        latest = port;
        used = Date.now();
        if (status.state === "open") engine?.terminal_write(m.id, m.data);
        break;
      case "drawn":
        drawn(m.id, m.bytes);
        break;
      case "active":
        // Back after a while: what happened elsewhere should be there at once.
        if (Date.now() - used > 20_000) sync.nudge(0);
        used = Date.now();
    }
  };
}

if ("SharedWorkerGlobalScope" in self) {
  (self as unknown as SharedWorkerGlobalScope).onconnect = (e) => attach(e.ports[0]);
} else {
  attach(self as unknown as DedicatedWorkerGlobalScope);
}
