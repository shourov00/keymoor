import type { ToPage, ToWorker, TransferRequest } from "./protocol";
import type {
  AskingMachine, Conflict, ContainerHost, Entry, FileEntry, Fix, ForwardState, HubAccess, HubOnServer, ImportSummary, Inventory, Kind, LinkedMachine, LinkedMachines, LoginReport, LogLine, LogPlaces, LogSource, MachineInvitation, PowerAction, Question, Sample, ServerFacts, SecurityLook, SessionState, ShellEvent, Suggestion, TerminalOptions, TransferReport, TunnelStats, Values, VaultStatus, WebReport,
} from "./types";

export class CoreError extends Error {
  /** cancelled, locked, read_only, login, offline, needs_root or failed */
  constructor(public kind: string, message: string) {
    super(message);
  }
  get cancelled() {
    return this.kind === "cancelled";
  }
}

export interface TerminalHandlers {
  output(data: Uint8Array): void;
  state(s: SessionState): void;
  shell(e: ShellEvent): void;
  passwordPrompt(asking: boolean): void;
  step(s: { kind: string; text: string }): void;
  banner(text: string): void;
}
/** Answers questions that come up while working; null cancels. */
export type Asker = (q: Question, settled: AbortSignal) => Promise<unknown>;

type Post = (m: ToWorker, transfer?: Transferable[]) => void;

function connect(receive: (m: ToPage) => void, broken: (why: string) => void): Post {
  if (typeof SharedWorker !== "undefined") {
    const w = new SharedWorker(new URL("../worker/worker.ts", import.meta.url), { type: "module", name: "core" });
    w.onerror = (e) => broken((e as ErrorEvent).message || "The app could not start.");
    w.port.onmessage = (e) => receive(e.data);
    return (m, t) => w.port.postMessage(m, t ?? []);
  }
  const w = new Worker(new URL("../worker/worker.ts", import.meta.url), { type: "module", name: "core" });
  w.onerror = (e) => broken(e.message || "The app could not start.");
  w.onmessage = (e) => receive(e.data);
  return (m, t) => w.postMessage(m, t ?? []);
}

export class Client {
  private post: Post;
  private n = 0;
  private waiting = new Map<number, { resolve(v: any): void; reject(e: unknown): void }>();
  private terminals = new Map<number, Partial<TerminalHandlers>>();
  private watching = new Map<number, (kind: string, value: any) => void>();
  private early = new Map<number, ToPage[]>();
  private askers = new Map<number, Asker>();
  private asking = new Map<number, AbortController>();
  private progress = new Map<number, (p: any) => void>();
  private listeners = new Map<string, Set<(v: any) => void>>();
  status: VaultStatus = { state: "loading", password: false, lockAfter: 0 };
  /** Used when a terminal or task has no asker of its own. */
  asker: Asker = async () => null;

  constructor() {
    this.post = connect((m) => this.receive(m), (why) => this.emit("crashed", why));
    const page = "page-" + crypto.randomUUID();
    void navigator.locks.request(page, () => {
      this.post({ t: "hello", page });
      return new Promise(() => {});
    });
  }

  on(kind: string, f: (v: any) => void): () => void {
    const all = this.listeners.get(kind) ?? new Set();
    this.listeners.set(kind, all.add(f));
    return () => all.delete(f);
  }
  private emit(kind: string, v: unknown) {
    this.listeners.get(kind)?.forEach((f) => f(v));
  }

  private receive(m: ToPage) {
    switch (m.t) {
      case "result":
      case "error": {
        const w = this.waiting.get(m.n);
        this.waiting.delete(m.n);
        if (m.t === "result") w?.resolve(m.value);
        else w?.reject(new CoreError(m.name, m.message));
        break;
      }
      case "output":
      case "event": {
        if (!m.id) {
          if (m.t !== "event") break;
          if (m.kind === "vault") this.status = m.value as VaultStatus;
          this.emit(m.kind, m.value);
          break;
        }
        if (m.t === "event" && m.kind === "progress") {
          this.progress.get(m.id)?.(m.value);
          break;
        }
        const w = this.watching.get(m.id);
        if (w && m.t === "event") {
          w(m.kind, m.value);
          break;
        }
        const t = this.terminals.get(m.id);
        if (!t) {
          // Events can overtake the answer that tells the terminal's id.
          const list = this.early.get(m.id) ?? [];
          if (list.length < 1000) this.early.set(m.id, [...list, m]);
          break;
        }
        this.deliver(t, m);
        break;
      }
      case "ask": {
        const settled = new AbortController();
        this.asking.set(m.q, settled);
        const ask = this.askers.get(m.id) ?? this.asker;
        ask(m.value as Question, settled.signal)
          .catch(() => null)
          .then((v) => {
            this.asking.delete(m.q);
            this.post({ t: "answer", q: m.q, value: v == null ? null : JSON.stringify(v) });
          });
        break;
      }
      case "asked":
        this.asking.get(m.q)?.abort();
    }
  }
  private deliver(t: Partial<TerminalHandlers>, m: ToPage) {
    if (m.t === "output") return t.output?.(m.data);
    if (m.t !== "event") return;
    const v = m.value as never;
    if (m.kind === "state") t.state?.(v);
    else if (m.kind === "shell") t.shell?.(v);
    else if (m.kind === "password_prompt") t.passwordPrompt?.(v);
    else if (m.kind === "step") t.step?.(v);
    else if (m.kind === "banner") t.banner?.(v);
  }

  call<T = void>(method: string, ...args: unknown[]): Promise<T> {
    return new Promise((resolve, reject) => {
      this.waiting.set(++this.n, { resolve, reject });
      this.post({ t: "call", n: this.n, method, args });
    });
  }
  /** Tells the vault that somebody is here, so it does not lock. */
  active() {
    this.post({ t: "active" });
  }

  data<T = null>(op: string, args: object = {}): Promise<T> {
    return this.call("data", op, args);
  }
  list<K extends keyof Values>(kind: K, vault?: string): Promise<Entry<Values[K]>[]> {
    return this.data("list", { kind, vault });
  }
  get<K extends keyof Values>(kind: K, id: string): Promise<Entry<Values[K]> | null> {
    return this.data("get", { kind, id });
  }
  /** Creates an item; fields left out get their defaults. Returns the id. */
  create<K extends keyof Values>(kind: K, value: Partial<Values[K]>, vault?: string): Promise<string> {
    return this.data("save", { kind, value, vault });
  }
  update<K extends keyof Values>(kind: K, id: string, value: Partial<Values[K]>, vault?: string) {
    return this.data("update", { kind, id, value, vault });
  }
  remove(id: string, vault?: string, withContents = false) {
    return this.data("delete", { id, vault, flag: withContents });
  }

  /** Without a host it is a shell of this computer. */
  async openTerminal({ host_id, ...options }: Omit<TerminalOptions, "host_id"> & { host_id: string | null }, handlers: Partial<TerminalHandlers>, asker?: Asker): Promise<TerminalLink> {
    const id = await (host_id ? this.call<number>("openTerminal", { host_id, ...options }) : this.call<number>("openLocal", options));
    this.terminals.set(id, handlers);
    if (asker) this.askers.set(id, asker);
    const early = this.early.get(id) ?? [];
    this.early.delete(id);
    early.forEach((m) => this.deliver(handlers, m));
    return new TerminalLink(this, id);
  }
  /** @internal */
  input(id: number, data: Uint8Array) {
    this.post({ t: "input", id, data });
  }
  /** @internal */
  drawn(id: number, bytes: number) {
    this.post({ t: "drawn", id, bytes });
  }
  /** @internal */
  forget(id: number) {
    this.terminals.delete(id);
    this.askers.delete(id);
    this.early.delete(id);
  }

  async task<T>(work: (id: number) => Promise<T>, asker?: Asker, progress?: (p: any) => void): Promise<T> {
    const id = await this.call<number>("task");
    if (asker) this.askers.set(id, asker);
    if (progress) this.progress.set(id, progress);
    try {
      return await work(id);
    } finally {
      this.askers.delete(id);
      this.progress.delete(id);
      void this.call("endTask", id);
    }
  }
  run(host: string, command: string): Promise<{ code: number | null; text: string }> {
    return this.task((id) => this.call("runCommand", id, host, command));
  }
  async openFiles(host: string, asRoot = false, asker?: Asker): Promise<Files> {
    const id = await this.call<number>("task");
    if (asker) this.askers.set(id, asker);
    try {
      return new Files(this, id, await this.call<string>("openFiles", id, host, asRoot));
    } catch (e) {
      void this.call("endTask", id);
      throw e;
    } finally {
      this.askers.delete(id);
    }
  }
  /** `started` gets the id for `transferControl`. */
  transfer(
    r: TransferRequest,
    progress?: (p: any) => void,
    asker?: Asker,
    started?: (id: number) => void,
  ): Promise<{ report: TransferReport; blob: Blob | null }> {
    return this.task((id) => (started?.(id), this.call("transfer", id, r)), asker, progress);
  }

  async startTunnel(rule: string, state: (s: ForwardState) => void, asker?: Asker): Promise<TunnelLink> {
    const id = await this.call<number>("task");
    if (asker) this.askers.set(id, asker);
    this.listen(id, { tunnel: state });
    try {
      await this.call("startTunnel", id, rule);
    } catch (e) {
      this.ignore(id);
      void this.call("endTask", id);
      throw e;
    }
    return new TunnelLink(this, id);
  }
  /** A way to a port that only the server itself reaches. */
  async openDoor(host: string, port: number, asker?: Asker): Promise<Door> {
    const id = await this.call<number>("openDoor", host, port);
    if (asker) this.askers.set(id, asker);
    return new Door(this, id);
  }

  async inspect(host: string, on: InspectorHandlers, asker?: Asker): Promise<InspectorLink> {
    const id = await this.call<number>("inspect", host);
    if (asker) this.askers.set(id, asker);
    this.listen(id, on as Record<string, (v: any) => void>);
    return new InspectorLink(this, id);
  }
  /** @internal Events that came before the id was known are not lost. */
  listen(id: number, on: Record<string, ((v: any) => void) | undefined>) {
    this.watching.set(id, (kind, v) => on[kind]?.(v));
    const early = this.early.get(id) ?? [];
    this.early.delete(id);
    early.forEach((m) => m.t === "event" && on[m.kind]?.(m.value));
  }
  /** @internal */
  ignore(id: number) {
    this.watching.delete(id);
    this.forget(id);
  }

  importPreview(files: Map<string, Uint8Array>, password?: string, vault = "personal"): Promise<ImportSummary> {
    return this.call("importPreview", vault, files, password);
  }
}

export class TerminalLink {
  constructor(private c: Client, readonly id: number) {}
  private encoder = new TextEncoder();
  write(data: string | Uint8Array) {
    this.c.input(this.id, typeof data === "string" ? this.encoder.encode(data) : data);
  }
  drawn(bytes: number) {
    this.c.drawn(this.id, bytes);
  }
  resize(cols: number, rows: number) {
    return this.c.call("resize", this.id, cols, rows);
  }
  reconnect() {
    return this.c.call("reconnect", this.id);
  }
  check(): Promise<boolean> {
    return this.c.call("check", this.id);
  }
  suggestions(): Promise<Suggestion[]> {
    return this.c.call("suggestions", this.id);
  }
  accept(s: Suggestion, run: boolean) {
    return this.c.call("accept", this.id, s, run);
  }
  importHistory(): Promise<number> {
    return this.c.call("importHistory", this.id);
  }
  typePassword(): Promise<boolean> {
    return this.c.call("typePassword", this.id);
  }
  directory(): Promise<string | undefined> {
    return this.c.call("directory", this.id);
  }
  upload(name: string, data: Uint8Array): Promise<string> {
    return this.c.call("upload", this.id, name, data);
  }
  record(on: boolean): Promise<string | undefined> {
    return this.c.call("record", this.id, on);
  }
  isRecording(): Promise<boolean> {
    return this.c.call("isRecording", this.id);
  }
  close() {
    this.c.forget(this.id);
    return this.c.call("closeTerminal", this.id);
  }
}

export class TunnelLink {
  constructor(private c: Client, readonly id: number) {}
  async stats(): Promise<[TunnelStats, string | null] | null> {
    return this.c.call("tunnelStats", this.id);
  }
  stop() {
    this.c.ignore(this.id);
    return this.c.call("stopTunnel", this.id);
  }
}
export class Door {
  constructor(private c: Client, readonly id: number) {}
  ask(method: string, path: string, headers: Record<string, string> = {}, body = new Uint8Array()): Promise<{ status: number; headers: Record<string, string>; body: Uint8Array<ArrayBuffer> }> {
    return this.c.call("askDoor", this.id, { method, path, headers }, body);
  }
  close() {
    this.c.ignore(this.id);
    return this.c.call("closeDoor", this.id);
  }
}

export interface InspectorHandlers {
  /** Bytes of the monitor's program on their way to the server, and how many there are. */
  sent?(s: [number, number]): void;
  facts?(f: ServerFacts): void;
  sample?(s: Sample): void;
  ended?(problem: string | null): void;
}
export class InspectorLink {
  constructor(private c: Client, readonly id: number) {}
  private do<T = null>(op: string, args: object = {}): Promise<T> {
    return this.c.call("inspectorDo", this.id, { op, ...args });
  }
  /** Live numbers every so many seconds; null pauses. */
  sample = (seconds: number | null) => this.c.call("sample", this.id, seconds);
  sampleAgain = () => this.c.call("sampleAgain", this.id);
  root = (on: boolean) => this.do("root", { on });
  logs = () => this.do<LogPlaces>("logs");
  search = (source: LogSource, text: string, lines: number) => this.do<LogLine[]>("search", { source, text, lines });
  web = (source: LogSource, minutes: number | null) => this.do<WebReport>("web", { source, minutes });
  logins = (minutes: number) => this.do<LoginReport>("logins", { minutes });
  inventory = () => this.do<Inventory>("inventory");
  containers = () => this.do<ContainerHost>("containers");
  service = (name: string, action: PowerAction) => this.do("service", { name, action });
  container = (name: string, action: PowerAction) => this.do("container", { name, action });
  end = (pid: number, force: boolean) => this.do("end", { pid, force });
  /** Tells a hub every minute how busy the server is, and with `security` who logs in and how it is locked; null ends that. */
  report = (url: string | null, security = false) => this.do("report", { url, security });
  security = () => this.do<SecurityLook>("security");
  /** The same at once; it says nothing about updates where counting them takes long. */
  securityQuick = () => this.do<SecurityLook>("security_quick");
  fix = (fix: Fix) => this.do("fix", { fix });
  block = (address: string) => this.do("block", { address });
  unblock = (address: string) => this.do("unblock", { address });
  /** Puts the Wazuh agent on the server and points it at `manager`; one that is there is only pointed anew. */
  wazuhInstall = (manager: string, name: string, password: string, version: string) => this.do("wazuh_install", { manager, name, password, version });
  hub = () => this.do<HubOnServer>("hub");
  hubInstall = (program: Uint8Array) => this.c.call<HubAccess>("installHub", this.id, program);
  hubAccess = () => this.do<HubAccess>("hub_access");
  hubRemove = () => this.do("hub_remove");
  machines = () => this.do<LinkedMachines>("machines");
  /** `machine` is the id of another open inspector. Gives the new host. */
  linkMachine = (machine: number) => this.do<string>("link_machine", { machine });
  inviteMachine = () => this.do<MachineInvitation>("invite_machine");
  endInvitation = (id: string) => this.do("end_invitation", { id });
  approveMachine = (asking: AskingMachine) => this.do<string>("approve_machine", { asking });
  saveMachine = (machine: LinkedMachine) => this.do<string>("save_machine", { machine });
  dropMachine = (machine: LinkedMachine) => this.do("drop_machine", { machine });
  closeMachines = () => this.do("close_machines");
  wazuhRemove = () => this.do("wazuh_remove");
  async follow(source: LogSource, lines: number, on: { lines(l: LogLine[]): void; notice(text: string): void; ended(problem: string | null): void }): Promise<() => void> {
    const log = await this.c.call<number>("followLog", this.id, source, lines);
    this.c.listen(log, on);
    return () => {
      this.c.ignore(log);
      void this.c.call("closeLog", log).catch(() => {});
    };
  }
  close() {
    this.c.ignore(this.id);
    return this.c.call("closeInspector", this.id);
  }
}

export class Files {
  constructor(private c: Client, readonly id: number, readonly home: string) {}
  private op<T = null>(op: string, args: object): Promise<T> {
    return this.c.call("files", this.id, op, args);
  }
  list = (path: string) => this.op<FileEntry[]>("list", { path });
  stat = (path: string) => this.op<FileEntry>("stat", { path });
  exists = (path: string) => this.op<boolean>("exists", { path });
  realPath = (path: string) => this.op<string>("real_path", { path });
  space = (path: string) => this.op<{ total: number; available: number }>("space", { path });
  makeDir = (path: string) => this.op("make_dir", { path });
  create = (path: string) => this.op("create", { path });
  rename = (path: string, to: string) => this.op("rename", { path, to });
  setMode = (path: string, mode: number, all = false) => this.op(all ? "mode_all" : "mode", { path, mode });
  delete = (path: string) => this.op("delete", { path });
  read = (path: string, limit = 5 << 20) => this.c.call<Uint8Array>("readFile", this.id, path, limit);
  write = (path: string, data: Uint8Array) => this.c.call("writeFile", this.id, path, data);
  close = () => this.c.call("closeFiles", this.id);
}
export type { Conflict, Kind };
