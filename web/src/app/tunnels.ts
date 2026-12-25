import type { TunnelLink } from "../core/client";
import type { Entry, ForwardState, PortRule, TunnelStats } from "../core/types";
import { askInDialog, attempt, core, find, library, report, toast, vault } from "./core";
import { here } from "./here";
import { Store } from "./store";

export interface Running { state: ForwardState; stats: TunnelStats }
export const tunnels = new Store<{ running: Record<string, Running> }>({ running: {} });
const fresh: Running = { state: { type: "connecting" }, stats: { open: 0, total: 0, sent: 0, received: 0 } };
const links = new Map<string, Promise<TunnelLink>>();

const put = (id: string, r: Partial<Running> | null) =>
  tunnels.set(({ running: { [id]: old, ...rest } }) => ({ running: r ? { ...rest, [id]: { ...(old ?? fresh), ...r } } : rest }));

export const summary = (r: PortRule) => {
  const at = `${r.bind_address || "localhost"}:${r.bind_port}`;
  return r.kind === "dynamic" ? `SOCKS proxy at ${at}` : `${r.kind === "remote" ? "server " : ""}${at} → ${r.target_host}:${r.target_port}`;
};
export const ruleName = (r: PortRule) => r.label || summary(r);

export async function startTunnel({ id, value }: Entry<PortRule>) {
  if (links.has(id)) return;
  put(id, {});
  const link = core.startTunnel(id, (state) => {
    if (state.type !== "stopped") return links.has(id) && put(id, { state });
    void stopTunnel(id);
    if (state.reason) toast(`${ruleName(value)}: ${state.reason}`, { kind: "bad" });
  }, askInDialog(ruleName(value)));
  links.set(id, link);
  await link.catch((e) => (links.delete(id), put(id, null), report(e)));
}
export async function stopTunnel(id: string) {
  const link = links.get(id);
  links.delete(id);
  put(id, null);
  await link?.then((l) => l.stop()).catch(() => {});
}
export const toggleTunnel = (e: Entry<PortRule>) => (links.has(e.id) ? stopTunnel(e.id) : startTunnel(e));
/** For numbers on the screen; to be called while they show. */
export async function readStats() {
  for (const [id, link] of links) {
    const found = await link.then((l) => l.stats()).catch(() => null);
    if (found && links.has(id)) put(id, { stats: found[0] });
  }
}

let started = false;
function automatic() {
  if (started || !here.value.now || !vault.value.ready) return;
  started = true;
  for (const r of library.value.port_rule) if (r.value.auto_start) void attempt(startTunnel(r));
}
here.subscribe(automatic);
vault.subscribe(automatic);
library.subscribe(() => {
  if (vault.value.ready) for (const id of links.keys()) if (!find("port_rule", id)) void stopTunnel(id);
});
