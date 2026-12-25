import { Check, CircleAlert, Copy, Ellipsis, Laptop, Lock, MonitorSmartphone, Pencil, Plus, Server as ServerIcon, SquareTerminal, Trash2, Undo2, X, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { ago, attempt, closeDialog, confirm, copy, find, library, openDialog, openMenu, title, toast, useItems } from "../app/core";
import { approve, closeServer, drop, endInvitation, invite, linkMachine, lookAt, machines, save, watchMachines } from "../app/machines";
import { connect } from "../app/sessions";
import { useStore } from "../app/store";
import type { CoreError } from "../core/client";
import type { AskingMachine, LinkedMachine, MachineInvitation } from "../core/types";
import { Button, Dialog, Empty, IconButton, menuAt, Select, Spinner } from "../ui";
import { editHost } from "./HostEditor";
import { Header, HostBadge } from "./parts";

const nameOf = (id: string) => { const h = find("host", id); return h ? title(h.value) : "a deleted host"; };

function Asking({ server, a }: { server: string; a: AskingMachine }) {
  const [busy, setBusy] = useState(false);
  const run = async (work: Promise<unknown>, done: string) => {
    setBusy(true);
    if (await attempt(work.then(() => true))) toast(done, { kind: "ok" });
    setBusy(false);
  };
  return (
    <section className="note warn" aria-label={`${a.offer.name} asks to be let in`}>
      <CircleAlert size={18} aria-hidden />
      <span className="grow"><b>{a.offer.name} asks to be let in</b><div className="small">{[a.offer.system, a.offer.user].filter(Boolean).join(", ")}. Approve it only if that machine shows the code <b className="mono" style={{ whiteSpace: "nowrap" }}>{a.code}</b>.</div></span>
      {busy ? <Spinner /> : <>
        <Button onClick={() => void run(endInvitation(server, a.id), "It was not let in")}>Refuse</Button>
        <Button kind="primary" onClick={() => void run(approve(server, a), `${a.offer.name} is a host now`)}>Approve</Button>
      </>}
    </section>
  );
}

function Machine({ server, m, host }: { server: string; m: LinkedMachine; host?: string }) {
  const saved = host ? find("host", host) : undefined;
  const name = saved ? title(saved.value) : m.name;
  const open = async () => {
    const id = host ?? (await attempt(save(server, m)));
    if (id) connect(id);
  };
  const remove = async () => {
    if (await confirm({ title: `Remove ${name}?`, text: `It cannot be reached through ${nameOf(server)} any more, and its host is deleted here. The machine itself stays as it is and stops calling.`, action: "Remove", danger: true }))
      if (await attempt(drop(server, m).then(() => true))) toast(`${name} is removed`, { kind: "ok" });
  };
  const state = m.online ? (m.since ? `Online, connected ${ago(m.since)}` : "Online") : m.seen ? `Offline, last seen ${ago(m.seen)}` : "Never connected";
  return (
    <li className="item">
      {saved ? <HostBadge host={saved.value} /> : <span className="badge plain"><Laptop size={18} aria-hidden /></span>}
      <button type="button" className="grow" onClick={() => void open()} aria-label={`Connect to ${name}`}>
        <div className="cut">{name}</div>
        <div className="cut sub">{m.system}</div>
        <div className={"cut small " + (m.online ? "ok" : "faint")}>{state}</div>
      </button>
      <IconButton label={`More for ${name}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
        { label: "Connect", icon: SquareTerminal, action: () => void open() },
        { label: "Edit host", icon: Pencil, disabled: !host, action: () => host && editHost(host) },
        null,
        { label: "Remove", icon: Trash2, danger: true, action: () => void remove() },
      ]))} />
    </li>
  );
}

const line = (Icon: LucideIcon, what: string, text: string) => <div className="row" style={{ alignItems: "flex-start" }}><Icon size={18} className="faint" aria-hidden /><span className="grow"><b>{what}</b><div className="small soft">{text}</div></span></div>;

function AddMachine() {
  const { hosts: linked, servers, at } = useStore(machines, (m) => m);
  const all = useItems("host").filter((h) => [null, "ssh", "mosh"].includes(h.value.protocol) && !linked.some((l) => l.host_id === h.id));
  const [server, setServer] = useState(servers[0] ?? "");
  const [machine, setMachine] = useState("");
  const [invited, setInvited] = useState<MachineInvitation | null>(null);
  const [system, setSystem] = useState<"unix" | "windows">("unix");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const names = all.map((h) => [h.id, title(h.value)] as [string, string]).sort((a, b) => a[1].localeCompare(b[1]));
  const byHand = machine === "other";
  const asks = invited && at[server]?.list?.asking.find((a) => a.id === invited.id);
  const go = async () => {
    setProblem("");
    setBusy(true);
    try {
      if (byHand) setInvited(await invite(server));
      else {
        const id = await linkMachine(server, machine);
        closeDialog();
        toast(`${nameOf(id)} can be reached from anywhere`, { kind: "ok" });
      }
    } catch (e) {
      setProblem((e as CoreError).kind === "cancelled" ? "Without logging in this is not possible." : (e as Error).message);
    }
    setBusy(false);
  };
  useEffect(() => {
    if (!invited) return;
    const t = setInterval(() => void lookAt(server), 3000);
    return () => clearInterval(t);
  }, [invited]);
  const cancel = () => {
    if (invited && !asks) void attempt(endInvitation(server, invited.id));
    closeDialog();
  };
  if (invited) return (
    <Dialog title="Run this on the machine" wide onClose={closeDialog} foot={<><Button onClick={cancel}>Cancel the invitation</Button><Button kind="primary" onClick={closeDialog}>Close</Button></>}>
      <Select label="It runs" value={system} onChange={(v) => setSystem(v as typeof system)} options={[["unix", "Linux or macOS"], ["windows", "Windows"]]} />
      <p className="small soft">{system === "unix" ? "Paste it into a terminal of the machine. It asks for the password of an administrator there." : "Paste it into PowerShell, started as an administrator. The Windows feature OpenSSH Server has to be on."} It works once, for one hour, and can only ask to be let in.</p>
      <pre className="note mono small" style={{ maxHeight: 180, overflow: "auto", margin: 0, whiteSpace: "pre" }}>{invited[system]}</pre>
      <Button icon={Copy} onClick={() => void copy(invited[system])}>Copy</Button>
      {asks ? <Asking server={server} a={asks} /> : <div className="row" role="status"><Spinner />Waiting for the machine. You can close this; it also appears under Machines.</div>}
    </Dialog>
  );
  return (
    <Dialog title="Add a machine" onClose={() => busy || closeDialog()} onSubmit={() => server && machine && !busy && void go()}
      foot={<><Button onClick={closeDialog} disabled={busy}>Cancel</Button><Button kind="primary" type="submit" disabled={!server || !machine || busy}>{byHand ? "Get the script" : "Add"}</Button></>}>
      {problem && <p className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span className="grow">{problem}</span></p>}
      <Select label="Machine" value={machine} onChange={setMachine} options={[["", "Choose"], ...names.filter(([id]) => id !== server), ["other", "Another one, which I set up by hand"]]} hint="One of your hosts, if this device reaches it now." />
      <Select label="Reach it through" value={server} onChange={setServer} options={[["", "Choose"], ...names.filter(([id]) => id !== machine)]} hint="A server with Linux and a public address." />
      {busy ? <div className="row" role="status"><Spinner />{byHand ? "Setting up the server…" : "Connecting the two. This takes up to a minute…"}</div> : <>
        {line(MonitorSmartphone, "On the machine", "A small script that starts with it and calls your server. No port is opened, and your router stays as it is. Nothing is downloaded: it uses the SSH that is there.")}
        {line(ServerIcon, "On the server", "An account without a password that may do nothing but hold the line, and a rule for it in the settings of SSH.")}
        {line(Lock, "Safe", "SSH stays encrypted from this device to the machine. The server passes it on and cannot read it.")}
        {line(Undo2, "Undo", "Remove the machine here at any time. Both need administrator rights now.")}
      </>}
    </Dialog>
  );
}
export const addMachine = () => openDialog(<AddMachine />);

export function Machines() {
  const { servers, hosts, at } = useStore(machines, (m) => m);
  useStore(library, (l) => l.host);
  useEffect(watchMachines, []);
  const online = servers.reduce((n, s) => n + (at[s]?.list?.machines.filter((m) => m.online).length ?? 0), 0);
  const close = async (s: string) => {
    if (await confirm({ title: `End private access through ${nameOf(s)}?`, text: "None of its machines can be reached through it any more, and their hosts are deleted here. The account and the rule are taken off the server.", action: "End", danger: true }))
      if (await attempt(closeServer(s).then(() => true))) toast("Private access is off", { kind: "ok" });
  };
  const button = <Button kind="primary" icon={Plus} onClick={addMachine}>Add a machine</Button>;
  return (
    <div className="page">
      <Header name="Machines">{online > 0 && <span className="chip ok"><Check size={14} aria-hidden />{online} online</span>}{servers.length > 0 && button}</Header>
      {!servers.length && <Empty icon={MonitorSmartphone} title="Reach your machines from anywhere" action={button}>A computer at home or a server without a public address calls one of your servers. You reach it through that one, without opening a port and without a VPN.</Empty>}
      {servers.map((s) => {
        const { list, problem } = at[s] ?? { list: null, problem: "" };
        return (
          <section key={s} aria-label={`Through ${nameOf(s)}`} className="col">
            <div className="row"><h2 className="grow">Through {nameOf(s)}</h2><IconButton label={`More for ${nameOf(s)}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [{ label: "End private access", icon: X, danger: true, action: () => void close(s) }]))} /></div>
            {problem && <p className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span className="grow">{problem}{list && " What you see may be old."}</span><Button tight onClick={() => void lookAt(s)}>Try again</Button></p>}
            {list?.asking.map((a) => <Asking key={a.id} server={s} a={a} />)}
            {!list && !problem && <div className="row"><Spinner />Asking {nameOf(s)}…</div>}
            {list?.problem && <p className="note warn"><CircleAlert size={18} aria-hidden />{list.problem}</p>}
            {list && !list.problem && (list.machines.length ? <ul className="cards grid broad">{list.machines.map((m) => <Machine key={m.id} server={s} m={m} host={hosts.find((h) => h.server_id === s && h.port === m.port)?.host_id} />)}</ul> : !list.asking.length && <p className="faint">No machines yet.</p>)}
          </section>
        );
      })}
    </div>
  );
}
