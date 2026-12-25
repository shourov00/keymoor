import type { Place } from "../core/protocol";
import type { Progress, TransferReport } from "../core/types";
import { askInDialog, core, report, save, toast } from "./core";
import { Store } from "./store";

export interface Transfer {
  id: number;
  name: string;
  /** Such as “to web-1”. */
  where: string;
  /** Asked for at each try, because a lost connection is made again under another number. */
  places: () => Promise<{ from: Place; to: Place }>;
  /** What a download is saved as. */
  saveAs?: string;
  state: "waiting" | "running" | "paused" | "done" | "failed" | "cancelled";
  progress?: Progress;
  problem?: string;
  report?: TransferReport;
  after?: () => void;
  task?: number;
}
export const transfers = new Store<{ all: Transfer[] }>({ all: [] });
let last = 0;
const put = (id: number, c: Partial<Transfer>) => transfers.set((t) => ({ all: t.all.map((x) => (x.id === id ? { ...x, ...c } : x)) }));
const get = (id: number) => transfers.value.all.find((t) => t.id === id);

export function transfer(t: Omit<Transfer, "id" | "state">) {
  transfers.set((s) => ({ all: [...s.all, { ...t, id: ++last, state: "waiting" }] }));
  next();
}
function next() {
  const all = transfers.value.all;
  const running = all.filter((t) => t.state === "running" || t.state === "paused").length;
  for (const t of all.filter((t) => t.state === "waiting").slice(0, Math.max(0, 3 - running))) void run(t);
}
async function run(t: Transfer) {
  put(t.id, { state: "running", progress: undefined, problem: undefined });
  try {
    const { report: r, blob } = await core.transfer({ ...(await t.places()), conflict: "ask" }, (progress) => put(t.id, { progress }), askInDialog(`Copying ${t.name}`), (task) => put(t.id, { task }));
    if (blob && r.files) save(blob, t.saveAs ?? t.name);
    const failed = r.failed.length;
    put(t.id, { state: failed ? "failed" : "done", report: r, problem: failed ? `${failed} could not be copied: ${r.failed[0].path}: ${r.failed[0].reason}` : undefined });
    if (failed) toast(`${t.name}: ${failed} files could not be copied`, { kind: "bad" });
  } catch (e) {
    const cancelled = (e as { kind?: string }).kind === "cancelled";
    put(t.id, cancelled ? { state: "cancelled" } : { state: "failed", problem: (e as Error).message });
    if (!cancelled) report(e);
  }
  t.after?.();
  next();
}
export function control(id: number, what: "pause" | "resume" | "cancel" | "again") {
  const t = get(id);
  if (!t) return;
  if (what === "again") return put(id, { state: "waiting" }), next();
  if (t.state === "waiting") return put(id, { state: "cancelled" });
  void core.call("transferControl", t.task, what);
  if (what !== "cancel") put(id, { state: what === "pause" ? "paused" : "running" });
}
export const tidy = () => transfers.set((t) => ({ all: t.all.filter((x) => ["waiting", "running", "paused"].includes(x.state)) }));
window.addEventListener("beforeunload", (e) => {
  if (transfers.value.all.some((t) => t.state === "running")) e.preventDefault();
});
