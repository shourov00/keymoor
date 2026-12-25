import { ArrowLeftToLine, ArrowRightToLine, Copy, Ellipsis, ExternalLink, Globe, Pencil, Play, Plus, Square, Trash2, TriangleAlert, Waypoints, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, bytes, closeDialog, confirm, core, find, library, openDialog, openMenu, report, title, useItems } from "../app/core";
import { useStore } from "../app/store";
import { readStats, ruleName, startTunnel, stopTunnel, summary, toggleTunnel, tunnels, type Running } from "../app/tunnels";
import type { Entry, PortRule } from "../core/types";
import { Button, Dialog, Empty, Input, IconButton, menuAt, SearchField, Select, Switch, type Choice } from "../ui";
import { Header, More } from "./parts";

const kinds: Record<PortRule["kind"], [name: string, icon: LucideIcon, about: string]> = {
  local: ["Local", ArrowRightToLine, "Opens a port on this device that leads to something the server can reach, such as its database."],
  remote: ["Remote", ArrowLeftToLine, "Opens a port on the server that leads back to this device or its network."],
  dynamic: ["Dynamic", Globe, "A SOCKS proxy on this device. Programs that use it go out through the server."],
};
const blank: PortRule = { label: "", kind: "local", host_id: "", bind_address: "127.0.0.1", bind_port: 0, target_host: "localhost", target_port: 0, auto_start: false };
const isPrivate = (address: string) => ["", "localhost", "127.0.0.1", "::1"].includes(address);

function RuleDialog({ entry }: { entry: Entry<PortRule> | null }) {
  const [r, put] = useState(entry?.value ?? blank);
  const [now, setNow] = useState(true);
  const hosts = useItems("host").filter((h) => [null, "ssh", "mosh"].includes(h.value.protocol));
  const set = (c: Partial<PortRule>) => put({ ...r, ...c });
  const port = (label: string, k: "bind_port" | "target_port") => (
    <Input label={label} value={r[k] ? String(r[k]) : ""} onChange={(v) => /^\d{0,5}$/.test(v) && Number(v) < 65536 && set({ [k]: Number(v) })} inputMode="numeric" mono />
  );
  const complete = !!r.host_id && r.bind_port > 0 && (r.kind === "dynamic" || r.target_port > 0);
  const save = async () => {
    const value = { ...r, label: r.label.trim(), bind_address: r.bind_address.trim() || "127.0.0.1", target_host: r.target_host.trim() || "localhost" };
    try {
      const running = !!entry && !!tunnels.value.running[entry.id];
      if (entry) await core.update("port_rule", entry.id, value, entry.vault);
      const id = entry?.id ?? (await core.create("port_rule", value));
      closeDialog();
      const saved: Entry<PortRule> = { id, vault: entry?.vault ?? "personal", value };
      if (running) await stopTunnel(id);
      library.set((l) => ({ port_rule: [...l.port_rule.filter((x) => x.id !== id), saved] }));
      if (entry ? running : now) await startTunnel(saved);
    } catch (e) {
      report(e);
    }
  };
  return (
    <Dialog title={entry ? "Edit port forwarding" : "New port forwarding"} onClose={closeDialog} onSubmit={() => complete && void save()}
      foot={<>{!entry && <Switch label="Start now" value={now} onChange={setNow} />}<span className="grow" /><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={!complete}>{entry ? "Save" : "Create"}</Button></>}>
      <ul className="list" role="radiogroup" aria-label="Kind" style={{ margin: "0 -8px" }}>
        {(Object.keys(kinds) as PortRule["kind"][]).map((k) => {
          const [name, Icon, about] = kinds[k];
          return <li key={k}><button type="button" role="radio" aria-checked={r.kind === k} aria-selected={r.kind === k} className="item" onClick={() => set({ kind: k })}><Icon size={18} aria-hidden /><span className="grow"><div>{name}</div><div className="small soft">{about}</div></span></button></li>;
        })}
      </ul>
      <Select label="Through" value={r.host_id} onChange={(host_id) => set({ host_id })} options={[["", "Choose a host"], ...hosts.map((h): Choice => [h.id, title(h.value)])]} />
      {port(r.kind === "remote" ? "The server listens at port" : "This device listens at port", "bind_port")}
      {r.kind !== "dynamic" && (
        <div className="pair">
          <Input label={r.kind === "remote" ? "and leads to, as seen from here" : "and leads to, as seen from the server"} value={r.target_host} onChange={(target_host) => set({ target_host })} placeholder="localhost" mono />
          {port("Port", "target_port")}
        </div>
      )}
      <Input label="Name" value={r.label} onChange={(label) => set({ label })} placeholder="Optional" />
      <More used={r.auto_start || !isPrivate(r.bind_address)}>
        <Switch label="Start with the app" value={r.auto_start} onChange={(auto_start) => set({ auto_start })} />
        <Input label="Listen at address" value={r.bind_address} onChange={(bind_address) => set({ bind_address })} placeholder="localhost" mono />
        {!isPrivate(r.bind_address) && <p className="note warn small"><TriangleAlert size={16} aria-hidden />Others in the network can use this port too.</p>}
      </More>
    </Dialog>
  );
}
export const newRule = () => openDialog(<RuleDialog entry={null} />);

function status({ state: s, stats }: Running): string {
  if (s.type === "active") return `Port ${s.port} · ${stats.open} open, ${stats.total} so far · ↑ ${bytes(stats.sent)} ↓ ${bytes(stats.received)}`;
  return s.type === "waiting" ? `${s.reason}. Next try in ${s.seconds} s.` : "Connecting…";
}
function Rule({ entry }: { entry: Entry<PortRule> }) {
  const r = entry.value;
  const running = useStore(tunnels, (t) => t.running[entry.id]);
  const [, Icon] = kinds[r.kind];
  const edit = () => openDialog(<RuleDialog entry={entry} />);
  const drop = async () => {
    if (await confirm({ title: `Delete “${ruleName(r)}”?`, text: "This cannot be undone.", action: "Delete", danger: true })) await attempt(core.remove(entry.id, entry.vault));
  };
  const host = find("host", r.host_id)?.value;
  return (
    <li className="item">
      <span className={"badge" + (running?.state.type === "active" ? " key" : " plain")}><Icon size={18} aria-hidden /></span>
      <button type="button" className="grow" onClick={edit}>
        <div className="cut">{ruleName(r)}</div>
        <div className="cut sub">{r.label ? `${summary(r)} · ` : ""}via {host ? title(host) : "a deleted host"}</div>
        {running && <div className={"cut small num " + (running.state.type === "active" ? "ok" : "warn")}>{status(running)}</div>}
      </button>
      {running?.state.type === "active" && r.kind === "local" && <IconButton label="Open in the browser" icon={ExternalLink} onClick={() => window.open(`http://localhost:${(running.state as { port: number }).port}`, "_blank", "noopener")} />}
      <Switch label={`Run ${ruleName(r)}`} bare value={!!running} onChange={() => void toggleTunnel(entry)} />
      <IconButton label={`More for ${ruleName(r)}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
        { label: running ? "Stop" : "Start", icon: running ? Square : Play, action: () => void toggleTunnel(entry) },
        { label: "Edit", icon: Pencil, action: edit },
        { label: "Duplicate", icon: Copy, action: () => void attempt(core.create("port_rule", { ...r, label: `${ruleName(r)} copy`, auto_start: false })) },
        null,
        { label: "Delete", icon: Trash2, danger: true, action: () => void drop() },
      ]))} />
    </li>
  );
}
export function Forwarding() {
  const [query, setQuery] = useState("");
  const rules = useItems("port_rule");
  const on = useStore(tunnels, (t) => t.running);
  const active = Object.keys(on).length;
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => document.hidden || void readStats(), 2000);
    return () => clearInterval(t);
  }, [active > 0]);
  const shown = rules.filter((r) => `${ruleName(r.value)} ${summary(r.value)}`.toLowerCase().includes(query.toLowerCase()));
  return (
    <div className="page">
      <Header name="Port forwarding">
        {active > 0 && <span className="chip ok">{active} running</span>}
        <SearchField value={query} onChange={setQuery} placeholder="Search" />
        <Button kind="primary" icon={Plus} onClick={newRule}>New rule</Button>
      </Header>
      {rules.length ? <ul className="cards grid broad">{shown.map((r) => <Rule key={r.id} entry={r} />)}</ul>
        : <Empty icon={Waypoints} title="No rules yet" action={<Button kind="primary" icon={Plus} onClick={newRule}>New rule</Button>}>Reach a database behind a server, show a local web site to the world, or browse through a server.</Empty>}
    </div>
  );
}
