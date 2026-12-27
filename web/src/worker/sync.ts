import type { Engine } from "../core/pkg/core_web.js";
import type { FirebaseSession, SyncStatus } from "../core/types";
import { isShared } from "../product";

const SOON = 4_000;
/** Until the next look for news. Everybody who shares a project shares its daily allowance, and each look uses some of it. */
function pause(shared: boolean, locked: boolean, unused: number) {
  if (!shared) return unused > 120_000 ? 30_000 : SOON;
  if (locked && unused < 600_000) return 10_000;
  return unused > 120_000 ? 1_800_000 : 120_000;
}

export class Sync {
  status: SyncStatus = { phase: "off", problem: null, last: null, project: null, uid: "", email: "", waiting: [] };
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<unknown> = Promise.resolve();
  private busy = false;
  private failures = 0;
  private due = 0;
  constructor(private engine: () => Engine | null, private used: () => number, private tell: () => void, private stored: () => Promise<void>, private arrived: (s: FirebaseSession[]) => void, private label: string) {}

  private get pause() {
    return pause(isShared(this.status.project?.project_id), this.status.phase === "locked", Date.now() - this.used());
  }
  private get off() {
    return this.status.phase === "off";
  }
  private set(s: Partial<SyncStatus>) {
    const next = { ...this.status, ...s };
    if (JSON.stringify(next) === JSON.stringify(this.status)) return;
    this.status = next;
    this.tell();
  }
  /** Runs one thing at a time, in order. */
  private inTurn<T>(work: () => Promise<T>): Promise<T> {
    const r = this.running.then(work, work);
    this.running = r.catch(() => {});
    return r;
  }
  private async op<T>(op: string, args: object = {}): Promise<T> {
    const e = this.engine();
    if (!e) throw Object.assign(new Error("The vault is locked."), { name: "locked" });
    return JSON.parse(await e.sync(op, JSON.stringify(args)));
  }

  async open() {
    await this.describe();
    await this.refresh();
    if (!this.off) this.soon(0);
  }
  private describe() {
    return this.op("describe", { about: { label: this.label } });
  }
  /** A page can tell better than the worker what this browser is. */
  async named(label: string) {
    if (label === this.label) return;
    this.label = label;
    if (this.engine()) await this.describe();
  }
  /** The vault closes. Resolves when nothing uses the core any more. */
  async close() {
    clearTimeout(this.timer);
    this.status = { ...this.status, phase: "off", waiting: [], last: null, problem: null };
    await this.running;
  }
  private async refresh() {
    const s = await this.op<{ project: SyncStatus["project"]; uid: string; email: string; syncs: boolean } | null>("status");
    const phase = !s?.syncs ? "off" : this.status.phase === "off" ? "working" : this.status.phase;
    this.set({ project: s?.project ?? null, uid: s?.uid ?? "", email: s?.email ?? "", phase, ...(phase === "off" ? { waiting: [], last: null } : {}) });
  }

  private soon(ms: number) {
    clearTimeout(this.timer);
    this.due = Date.now() + ms;
    this.timer = setTimeout(() => void this.round().catch(() => {}), ms);
  }
  /** Something changed here, or somebody came back. */
  nudge(ms = 700) {
    if (this.off || this.busy) return;
    if (this.due - Date.now() > ms) this.soon(ms);
  }
  async changed() {
    if (!this.off && !this.busy && (await this.op<boolean>("pending"))) this.nudge();
  }

  round() {
    return this.inTurn(async () => {
      if (this.off) return;
      this.busy = true;
      try {
        const r = await this.op<{ state: string; waiting: SyncStatus["waiting"]; arrivals: FirebaseSession[] }>("round");
        this.failures = 0;
        if (r.arrivals.length) this.arrived(r.arrivals);
        this.set({ phase: r.state === "locked" ? "locked" : "ready", problem: null, waiting: r.waiting, last: Math.round(Date.now() / 1000) });
      } catch (e) {
        const { name, message } = e as Error;
        if (name === "RuntimeError") throw e;
        if (!this.engine()) return;
        this.failures++;
        this.set({ phase: name === "offline" ? "offline" : name === "login" ? "signed_out" : "failed", problem: message });
        // It may have been switched off: the data was deleted elsewhere.
        await this.refresh();
      } finally {
        this.busy = false;
        if (!this.off && this.engine()) {
          this.soon(this.failures ? Math.min(SOON * 2 ** this.failures, 300_000) : this.pause);
        }
      }
    });
  }

  async call(op: string, args: object) {
    const r = await this.inTurn(() => this.op(op, args)).catch(async (e) => {
      // Another device may have signed this one out, and the core stopped by itself.
      if (e.name === "login" && !this.off) this.soon(0);
      throw e;
    });
    await this.stored();
    await this.refresh();
    if (op === "start") this.set({ phase: (r as { state: string }).state === "locked" ? "locked" : "ready", problem: null, last: Math.round(Date.now() / 1000) });
    if (["resume", "unlock", "unlock_passphrase", "answer", "revoke", "set_passphrase", "recovery_key", "contents", "end_sessions"].includes(op)) await this.round();
    else if (!this.off) this.soon(this.pause);
    return r;
  }
}
