// Machines that call one of the user's servers and are reached through it. The server knows which of them are there.
import type { InspectorLink } from "../core/client";
import type { AskingMachine, LinkedMachine, LinkedMachines, MachineHost, MachineInvitation } from "../core/types";
import { askInDialog, core, find, title } from "./core";
import { place } from "./sessions";
import { Store } from "./store";

export interface Way { list: LinkedMachines | null; problem: string }
export const machines = new Store<{ servers: string[]; hosts: MachineHost[]; at: Record<string, Way> }>({ servers: [], hosts: [], at: {} });

const NAME = "machine-servers";
/** Without machines nothing in the vault tells that a server was set up. */
const chosen = (): string[] => JSON.parse(localStorage.getItem(NAME) ?? "[]");
const choose = (ids: string[]) => localStorage.setItem(NAME, JSON.stringify(ids));

const links = new Map<string, Promise<InspectorLink>>();
let working = 0;
export function link(host: string): Promise<InspectorLink> {
  const known = links.get(host);
  if (known) return known;
  const h = find("host", host);
  // Without anyone looking, a question for a password would come out of nowhere.
  const asker = askInDialog(h ? title(h.value) : "Machines");
  const opening = core.inspect(host, {}, async (q, settled) => (working || (place.value.view === "section" && place.value.section === "machines") ? asker(q, settled) : null));
  links.set(host, opening);
  opening.catch(() => links.delete(host));
  return opening;
}
function forget(host: string) {
  void links.get(host)?.then((l) => l.close()).catch(() => {});
  links.delete(host);
}

export async function lookAt(server: string) {
  let way: Way;
  try {
    way = { list: await (await link(server)).machines(), problem: "" };
  } catch (e) {
    way = { list: machines.value.at[server]?.list ?? null, problem: (e as Error).message };
    forget(server);
  }
  machines.set((m) => ({ at: { ...m.at, [server]: way } }));
}
/** `again` also asks servers that did not answer: trying those every few seconds could lock the user out. */
export async function lookAtAll(again = false) {
  const hosts = await core.data<MachineHost[]>("machine_hosts");
  const servers = [...new Set([...hosts.map((h) => h.server_id), ...chosen()])].filter((s) => find("host", s));
  machines.set({ hosts, servers });
  await Promise.all(servers.filter((s) => again || !machines.value.at[s]?.problem).map(lookAt));
}
let looking = 0;
export function watchMachines() {
  let busy = false;
  const go = (again: boolean) => {
    if (busy || (!again && document.hidden)) return;
    busy = true;
    void lookAtAll(again).catch(() => {}).finally(() => (busy = false));
  };
  go(true);
  looking++;
  const timer = setInterval(() => go(false), 6000);
  return () => {
    clearInterval(timer);
    looking--;
    setTimeout(() => looking || working || [...links.keys()].forEach(forget), 60_000);
  };
}

async function changing<T>(server: string, work: (l: InspectorLink) => Promise<T>): Promise<T> {
  working++;
  try {
    return await work(await link(server));
  } finally {
    working--;
    await lookAtAll(true).catch(() => {});
  }
}
const add = (server: string) => choose([...new Set([...chosen(), server])]);
export const linkMachine = (server: string, host: string) => changing(server, async (l) => {
  const m = await link(host);
  const id = await l.linkMachine(m.id);
  forget(host);
  add(server);
  return id;
});
export const invite = (server: string): Promise<MachineInvitation> => changing(server, async (l) => (add(server), l.inviteMachine()));
export const endInvitation = (server: string, id: string) => changing(server, (l) => l.endInvitation(id));
export const approve = (server: string, a: AskingMachine) => changing(server, (l) => l.approveMachine(a));
export const save = (server: string, m: LinkedMachine) => changing(server, (l) => l.saveMachine(m));
export const drop = (server: string, m: LinkedMachine) => changing(server, (l) => l.dropMachine(m));
export const closeServer = (server: string) => changing(server, async (l) => {
  for (const m of (await l.machines()).machines) await l.dropMachine(m);
  await l.closeMachines();
  choose(chosen().filter((s) => s !== server));
});
