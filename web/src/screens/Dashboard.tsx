import { Activity, ChevronsUpDown, CircleAlert, Cpu, Ellipsis, FolderOpen, HeartPulse, OctagonX, RefreshCw, RotateCw, Search, ShieldCheck, SquareTerminal, X } from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { attempt, bytes, confirm, copy, count, duration, find, library, openDialog, openMenu, toast, useItems } from "../app/core";
import { dash, server, type DashTab, type Server } from "../app/servers";
import { connect } from "../app/sessions";
import { Store, useStore } from "../app/store";
import type { Process, Sample } from "../core/types";
import { Button, Empty, IconButton, menuAt, SearchField, Segments, Spinner } from "../ui";
import { Chart, Meter, Tile } from "../ui/charts";
import { Containers } from "./Containers";
import { LogView, Logins, WebTraffic } from "./DashboardLogs";
import { showFiles } from "./Files";
import { monitorServer } from "./Monitor";
import { Header, HostBadge, HostPicker } from "./parts";
import { ServerSecurity } from "./ServerSecurity";
import { Services } from "./Services";

const tabs: { id: DashTab; name: string }[] = [
  { id: "overview", name: "Overview" },
  { id: "containers", name: "Containers" },
  { id: "logs", name: "Logs" },
  { id: "web", name: "Web traffic" },
  { id: "logins", name: "Logins" },
  { id: "services", name: "Services" },
  { id: "security", name: "Security" },
];
const span = new Store<{ minutes: number; by: "cpu" | "memory" }>({ minutes: 5, by: "cpu" });

export const percent = (v: number) => `${v < 10 && v % 1 ? v.toFixed(1) : Math.round(v)}%`;
export const rate = (v: number) => `${bytes(Math.round(v))}/s`;
const state = (v: number, warn: number, bad: number) => (v >= bad ? ("bad" as const) : v >= warn ? ("warn" as const) : undefined);

function choose() {
  openDialog(<HostPicker title="Which server?" done={([host]) => host && dash.set({ host, source: null })} />);
}
export function Dashboard() {
  const { host, tab } = useStore(dash, (d) => d);
  useItems("host");
  const recent = useStore(library, (l) => l.recent);
  const entry = find("host", host);
  if (!entry) {
    const last = recent.map((r) => find("host", r.host_id)).filter((h) => !!h).slice(0, 6);
    return (
      <div className="page">
        <Header name="Dashboard" />
        <Empty icon={Activity} title="See what a server is doing" action={<Button kind="primary" icon={Search} onClick={choose}>Choose a server</Button>}>
          Load, memory, disks, logs, visitors and logins, read over SSH. Nothing gets installed on the server.
        </Empty>
        {last.length > 0 && <ul className="cards grid">{last.map((h) => (
          <li key={h.id} className="card"><button type="button" className="cardmain" onClick={() => dash.set({ host: h.id })}><HostBadge host={h.value} /><span className="grow"><span className="cut name">{h.value.label || h.value.address}</span><span className="cut sub mono">{h.value.address}</span></span></button></li>
        ))}</ul>}
      </div>
    );
  }
  return <Looking key={entry.id} s={server(entry.id)} tab={tab} />;
}

function Looking({ s, tab }: { s: Server; tab: DashTab }) {
  const v = useStore(s.view, (v) => v);
  useStore(library, (l) => l);
  const host = find("host", s.host)!.value;
  useEffect(() => {
    // Numbers pause while the browser shows something else.
    const look = () => (document.hidden ? s.rest() : s.watch());
    look();
    document.addEventListener("visibilitychange", look);
    return () => (document.removeEventListener("visibilitychange", look), s.rest());
  }, [s]);
  const more = [
    { label: "Open a terminal", icon: SquareTerminal, action: () => connect(s.host) },
    { label: "Files", icon: FolderOpen, action: () => void showFiles(s.host) },
    { label: "Monitor around the clock", icon: HeartPulse, action: () => void monitorServer(s.host) },
    null,
    v.root ? { label: "Stop reading as administrator", icon: ShieldCheck, action: () => void s.setRoot(false) } : { label: "Read as administrator", icon: ShieldCheck, action: () => void s.setRoot(true) },
    { label: "Disconnect", icon: X, action: () => (s.close(), dash.set({ host: null })) },
  ];
  return (
    <div className="page dash">
      <header className="dashhead">
        <button type="button" className="row who" onClick={choose} aria-label={`Server: ${s.name}. Change`}>
          <HostBadge host={host} size={28} />
          <h1 className="cut">{s.name}</h1>
          <ChevronsUpDown size={15} className="faint" aria-hidden />
        </button>
        <span className="row small soft" role="status">
          {v.state === "live" ? <><span className="dot ok" />Live</> : v.state === "connecting" ? <><span className="dot busy" />Connecting</> : <><span className="dot bad" />Not connected</>}
        </span>
        {v.root && <span className="chip accent"><ShieldCheck size={12} aria-hidden />Administrator</span>}
        <span className="grow" />
        <Button icon={SquareTerminal} onClick={() => connect(s.host)}>Terminal</Button>
        <IconButton label="More" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, more))} />
      </header>
      <div className="dashtabs" role="tablist" aria-label="What to show">
        {tabs.map((t) => <button key={t.id} type="button" role="tab" aria-selected={t.id === tab} onClick={() => dash.set({ tab: t.id })}>{t.name}</button>)}
      </div>
      {v.state === "ended" && (
        <div className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span className="grow">{v.problem ? v.problem.charAt(0).toUpperCase() + v.problem.slice(1) : "The connection ended."}</span><Button tight icon={RefreshCw} onClick={() => s.watch()}>Connect again</Button></div>
      )}
      {tab === "overview" && <Overview s={s} />}
      {tab === "containers" && <Containers s={s} />}
      {tab === "logs" && <LogView s={s} />}
      {tab === "web" && <WebTraffic s={s} />}
      {tab === "logins" && <Logins s={s} />}
      {tab === "services" && <Services s={s} />}
      {tab === "security" && <ServerSecurity s={s} />}
    </div>
  );
}

export function AsRoot({ s, children }: { s: Server; children: ReactNode }) {
  const root = useStore(s.view, (v) => v.root);
  const [busy, set] = useState(false);
  if (root) return null;
  return (
    <div className="note"><ShieldCheck size={18} aria-hidden /><span className="grow">{children}</span>
      <Button tight disabled={busy} onClick={async () => { set(true); await s.setRoot(true); set(false); }}>Read as administrator</Button>
    </div>
  );
}
/** With `keep`, the last read shows at once while reading again; `first` is something quicker to show before that. */
export function useLoaded<T>(load: () => Promise<T>, on: unknown[], keep?: { of: Server; name: string; first?: () => Promise<T> }) {
  const [v, set] = useState<{ data?: T; error?: string; needsRoot?: boolean; busy: boolean }>({ busy: true });
  const [turn, again] = useState(0);
  useEffect(() => {
    let current = true;
    const old = keep?.of.remembered.get(keep.name) as T | undefined;
    set((v) => ({ ...v, data: old ?? v.data, busy: true }));
    const quick = old === undefined && keep?.first ? keep.first().then((data) => void (current && set((v) => ({ ...v, data: v.data ?? data })))) : Promise.resolve();
    quick.then(load).then((data) => { keep?.of.remembered.set(keep.name, data); if (current) set({ data, busy: false }); }, (e) => current && set((v) => ({ data: v.data, error: (e as Error).message, needsRoot: (e as { kind?: string }).kind === "needs_root", busy: false })));
    return () => void (current = false);
  }, [...on, turn]);
  return { ...v, reload: () => again((t) => t + 1) };
}

function Overview({ s }: { s: Server }) {
  const { samples, facts, state: is } = useStore(s.view, (v) => v);
  const { minutes, by } = useStore(span, (v) => v);
  const last = samples.at(-1);
  const seen = useMemo(() => {
    const from = (last?.at ?? 0) - minutes * 60;
    const all = samples.filter((x) => x.at >= from);
    // Never more points than can be told apart.
    const every = Math.ceil(all.length / 600);
    return every > 1 ? all.filter((_, i) => (all.length - 1 - i) % every === 0) : all;
  }, [samples, minutes]);
  if (!last) return is === "ended" ? null : <div className="empty"><Spinner label="Connecting" /><p>Reading the first numbers…</p></div>;
  const now = last.s;
  const times = seen.map((x) => x.at);
  const of = (f: (s: Sample) => number) => seen.map((x) => f(x.s));
  const cores = now.cores.length || 1;
  const memory = (now.memory.used / (now.memory.total || 1)) * 100;
  const disk = now.volumes.reduce<Sample["volumes"][number] | null>((a, b) => (!a || b.used / b.total > a.used / a.total ? b : a), null);
  const full = disk ? (disk.used / (disk.used + disk.available || 1)) * 100 : 0;
  return (
    <>
      {facts?.needs_restart && <div className="note warn"><RotateCw size={18} aria-hidden /><span>Installed updates wait for a restart of this server.</span></div>}
      <div className="tiles">
        <Tile name="Processor" value={percent(now.cpu.used)} state={state(now.cpu.used, 80, 95)} detail={`Load ${now.load.map((l) => l.toFixed(2)).join("  ")}`}><Meter share={now.cpu.used} label="Processor" warn={80} bad={95} /></Tile>
        <Tile name="Memory" value={percent(memory)} state={state(memory, 85, 95)} detail={`${bytes(now.memory.used)} of ${bytes(now.memory.total)}`}><Meter share={memory} label="Memory" warn={85} bad={95} /></Tile>
        {disk && <Tile name={`Disk ${disk.mount}`} value={percent(full)} state={state(full, 80, 92)} detail={`${bytes(disk.available)} free`}><Meter share={full} label="Disk" /></Tile>}
        <Tile name="Network" value={rate(now.received)} detail={`in, ${rate(now.sent)} out`} />
        <Tile name="Running for" value={duration(now.uptime).split(" ").slice(0, 2).join(" ")} detail={`${count(now.process_count, "process", "processes")}, ${count(now.connections, "connection")}`} />
      </div>
      <div className="row">
        <h2 className="sectionhead grow">History</h2>
        <Segments label="Time" value={String(minutes) as "5"} onChange={(m) => span.set({ minutes: Number(m) })} options={[{ value: "5", label: "5 min" }, { value: "15" as "5", label: "15 min" }, { value: "60" as "5", label: "1 hour" }]} />
      </div>
      <div className="charts">
        <Chart title="Processor" times={times} format={percent} max={100} series={[{ name: "In use", color: "var(--chart-1)", values: of((s) => s.cpu.used) }]}
          more={(i) => { const c = seen[i].s.cpu; return [["programs", percent(c.programs)], ["system", percent(c.system)], ["waiting for disks", percent(c.waiting)], ...(c.stolen > 0.5 ? [["taken by the host", percent(c.stolen)] as [string, string]] : [])]; }} />
        <Chart title="Memory" times={times} format={(v) => bytes(Math.round(v))} max={now.memory.total} series={[{ name: "In use", color: "var(--chart-1)", values: of((s) => s.memory.used) }]}
          more={(i) => { const m = seen[i].s.memory; return [["files kept ready", bytes(m.cached)], ...(m.swap_total ? [["on disk (swap)", bytes(m.swap_used)] as [string, string]] : [])]; }} />
        <Chart title="Network" form="line" times={times} format={rate} series={[{ name: "In", color: "var(--chart-1)", values: of((s) => s.received) }, { name: "Out", color: "var(--chart-2)", values: of((s) => s.sent) }]} />
        <Chart title="Disks" form="line" times={times} format={rate} series={[{ name: "Read", color: "var(--chart-1)", values: of((s) => s.disk_read) }, { name: "Written", color: "var(--chart-2)", values: of((s) => s.disk_written) }]} more={(i) => [["busy", percent(seen[i].s.disk_busy)]]} />
      </div>
      <div className="dashcols">
        <Processes s={s} list={now.processes} by={by} total={now.memory.total} />
        <div className="col" style={{ gap: "var(--space-4)" }}>
          <section className="chart">
            <header><h3>Disk space</h3></header>
            <ul className="meters">{now.volumes.map((d) => {
              const p = (d.used / (d.used + d.available || 1)) * 100;
              return <li key={d.mount} title={`${d.device}, ${d.kind}`}><span className="row"><span className="cut mono grow">{d.mount}</span><span className="num small soft nowrap">{bytes(d.available)} free of {bytes(d.total)}</span></span><Meter share={p} label={d.mount} />{(d.files_used ?? 0) > 80 && <span className="small bad">{percent(d.files_used!)} of the possible files exist</span>}</li>;
            })}</ul>
          </section>
          <section className="chart">
            <header><h3>Processors</h3><span className="chartnote num">{now.cores.length}</span></header>
            <ul className="cores">{now.cores.slice(0, 128).map((c, i) => <li key={i} title={`Processor ${i + 1}: ${percent(c)}`}><Meter share={c} label={`Processor ${i + 1}`} warn={101} bad={101} /><span className="num small faint">{Math.round(c)}</span></li>)}</ul>
          </section>
          {facts && (
            <section className="chart">
              <header><h3>About</h3></header>
              <dl className="facts">
                {([["Name", facts.host], ["System", facts.system], ["Kernel", `${facts.kernel} ${facts.machine}`], ["Processor", `${facts.processor || facts.machine}${cores > 1 ? ` × ${cores}` : ""}`], ["Runs on", facts.virtualization && `${/docker|lxc|podman|container|openvz|wsl/.test(facts.virtualization) ? "a container" : "a virtual machine"} (${facts.virtualization})`], ["Addresses", facts.addresses.join(", ")], ["Logged in", now.logged_in.join(", ")]] as [string, string][]).filter(([, v]) => v).map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}
              </dl>
            </section>
          )}
        </div>
      </div>
    </>
  );
}

function Processes({ s, list, by, total }: { s: Server; list: Process[]; by: "cpu" | "memory"; total: number }) {
  const [query, set] = useState("");
  const q = query.toLowerCase();
  const shown = [...list].filter((p) => !q || `${p.pid} ${p.name} ${p.command} ${p.user}`.toLowerCase().includes(q)).sort((a, b) => (by === "cpu" ? b.cpu - a.cpu || b.memory - a.memory : b.memory - a.memory)).slice(0, 25);
  const end = async (p: Process, force: boolean) => {
    if (!(await confirm({ title: `${force ? "Force" : "Ask"} “${p.name}” to end?`, text: force ? `Process ${p.pid} stops at once and cannot save anything first.` : `Process ${p.pid} of ${p.user} gets the chance to save its work.`, action: force ? "Force to end" : "End", danger: true }))) return;
    if ((await attempt((await s.link()).end(p.pid, force))) !== undefined) toast(`Told “${p.name}” to end`, { kind: "ok" });
  };
  return (
    <section className="chart processes">
      <header><h3>Processes</h3><span className="grow" />
        <SearchField className="small" value={query} onChange={set} placeholder="Filter processes" />
        <Segments label="Sort by" value={by} onChange={(by) => span.set({ by })} options={[{ value: "cpu", label: "Processor" }, { value: "memory", label: "Memory" }]} />
      </header>
      <table className="table">
        <thead><tr><th>Name</th><th className="opt">User</th><th className="right">CPU</th><th className="right">Memory</th><th className="opt right">Running</th><th><span className="sr">Actions</span></th></tr></thead>
        <tbody>{shown.map((p) => (
          <tr key={p.pid}>
            <td title={p.command}><span className="cut">{p.name}</span><span className="cut faint small mono">{p.pid} {p.command}</span></td>
            <td className="opt"><span className="cut">{p.user}</span></td>
            <td className="right num">{percent(p.cpu)}</td>
            <td className="right num" title={percent((p.memory / total) * 100)}>{bytes(p.memory)}</td>
            <td className="opt right num nowrap">{duration(p.age)}</td>
            <td><IconButton tight label={`More for ${p.name}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
              { label: "Copy the command", icon: Cpu, action: () => void copy(p.command) },
              null,
              { label: "End", icon: X, danger: true, action: () => void end(p, false) },
              { label: "Force to end", icon: OctagonX, danger: true, action: () => void end(p, true) },
            ]))} /></td>
          </tr>
        ))}</tbody>
      </table>
      {!shown.length && <p className="faint small">No process matches. Only the busiest and the largest are listed.</p>}
    </section>
  );
}
