import { ArrowLeft, BellOff, BellRing, CircleAlert, Copy, Ellipsis, Globe, HeartPulse, Network, Pause, Pencil, Play, Plus, Radar, RefreshCw, Server as ServerIcon, ShieldCheck, Signpost, SquareTerminal, Trash2, Activity, Unplug, Wrench, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ago, attempt, bytes, closeDialog, confirm, copy, count, duration, find, openDialog, openMenu, report, title, toast, useItems } from "../app/core";
import { checkNow, configOf, forgetServer, lookHere, monitors, refreshChannels, refreshMonitors, removeMonitor, saveMonitor, seen, seenAt, showMonitor, thisDevice, watchOf, watchServer, type Beat, type Container, type ContainerReport, type Monitor as Watched, type MonitorHistory, type MonitorTab, type SecurityWatch, type What } from "../app/monitors";
import { here } from "../app/here";
import { choose, remote, tryAgain, waitsNow, watcher, type Remote } from "../app/remote";
import { server, showDashboard } from "../app/servers";
import { Store, useStore } from "../app/store";
import { Button, Dialog, Empty, IconButton, Input, menuAt, SearchField, Segments, Spinner, Switch, type MenuItem } from "../ui";
import { Chart, Meter, spanName, Tile } from "../ui/charts";
import { percent, rate } from "./Dashboard";
import { editMonitor, leaveEditor, MonitorEditor, monitorEditing } from "./MonitorEditor";
import { chooseServer, HubBar, installOn } from "./HubInstall";
import { Notifications, StatusPage } from "./MonitorSettings";
import { Header, HostPicker } from "./parts";
import { Findings, levelKind } from "./ServerSecurity";

export const kinds: Record<What["kind"], { name: string; icon: LucideIcon }> = {
  web: { name: "Website", icon: Globe },
  port: { name: "Port", icon: Network },
  ping: { name: "Ping", icon: Radar },
  dns: { name: "DNS name", icon: Signpost },
  heartbeat: { name: "Job that calls in", icon: HeartPulse },
  server: { name: "Server", icon: ServerIcon },
};
const tabs: { id: MonitorTab; name: string }[] = [{ id: "monitors", name: "Monitors" }, { id: "notifications", name: "Notifications" }, { id: "status", name: "Status page" }];
const span = new Store<{ hours: number }>({ hours: 24 });

const ms = (v: number) => (!v ? "0 ms" : v >= 1000 ? `${(v / 1000).toFixed(v < 9950 ? 1 : 0)} s` : v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`);
/** Never rounded up to a perfect record. */
const uptime = (v: number | null | undefined) => (v == null ? "–" : v === 100 ? "100%" : `${(Math.floor(v * 100) / 100).toFixed(v < 99 ? 1 : 2)}%`);
const clock = (at: number) => new Date(at * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
const sentence = (t: string) => t.charAt(0).toUpperCase() + t.slice(1);
export function target(m: What): string {
  if (m.kind === "web") return m.url.replace(/^https?:\/\//, "").replace(/\/$/, "");
  if (m.kind === "port") return `${m.host}:${m.port}`;
  if (m.kind === "ping") return m.host;
  if (m.kind === "dns") return `${m.host} ${m.record}`;
  return "";
}
const tone = (m: Watched) => (m.state === "down" ? "bad" : m.troubles.length || m.state === "unsure" ? "warn" : m.state === "up" ? "ok" : "");
function word(m: Watched): string {
  const t = duration(Date.now() / 1000 - m.since);
  if (m.state === "down") return `Down for ${t}`;
  if (m.state === "unsure") return "Failed once, looking again";
  if (m.state === "paused") return "Paused";
  if (m.state === "waiting") return m.kind === "heartbeat" ? "Waiting for the first call" : m.kind === "server" ? "Waiting for the first numbers" : "Checking";
  return m.troubles.length ? sentence(m.troubles[0].reason).replace(/\.$/, "") : `Up for ${t}`;
}

/** One bar per check or day, the newest on the right. A failed one is taller as well as red. */
function Beats({ bars, label, large }: { bars: { state: number | null; title: string }[]; label: string; large?: boolean }) {
  return <span className={"beats" + (large ? " large" : "")} role="img" aria-label={label}>{bars.map((b, i) => <i key={i} className={b.state === null ? "" : ["bad", "ok", "warn"][b.state]} title={b.title} />)}</span>;
}
const ofChecks = (beats: Beat[], n: number) => [
  ...Array.from({ length: Math.max(0, n - beats.length) }, () => ({ state: null, title: "" })),
  ...beats.slice(-n).map(([at, state, t]) => ({ state, title: `${spanName(at)}: ${["down", "up", "failed, not sure yet"][state]}${t === null ? "" : `, ${ms(t)}`}` })),
];

export const stateOf = (list: Watched[]) => (list.some((m) => m.state === "down") ? "bad" : list.some((m) => m.troubles.length || m.state === "unsure") ? "warn" : list.some((m) => m.state !== "paused") ? "ok" : "");
export function setUpServer(host: string) {
  openDialog(<SetUp host={host} />);
}
export async function showHub(at: Remote | null): Promise<boolean> {
  if (at === remote.value.at) return true;
  if (!(await leaveEditor())) return false;
  await choose(at);
  return true;
}
/** Shows how a server does, or begins to watch it: from a hub it reaches, else from one of its own. */
export async function monitorServer(host: string) {
  if (!monitors.value.list) await refreshMonitors();
  const known = watchOf(host);
  if (known) return void ((await showHub(known.at)) && showMonitor(known.monitor.id));
  if (!here.value.now) return setUpServer(host);
  const at = [remote.value.at, ...remote.value.all, null].find((at) => reaches(at, host));
  if (at === undefined) installOn(host);
  else if (await showHub(at)) setUpServer(host);
}
function newMonitor(): MenuItem[] {
  const own = (["web", "port", "ping", "dns", "heartbeat"] as const).map((k) => ({ label: kinds[k].name, icon: kinds[k].icon, action: () => editMonitor(null, k) }));
  return [...own, null, { label: "Server: load, memory, disks", icon: ServerIcon, action: () => openDialog(<HostPicker title="Which server?" done={([h]) => h && setTimeout(() => void monitorServer(h))} />) }];
}

const onThisComputer = (host: string) => /^(localhost|127\.|::1)/.test(find("host", host)!.value.address);
const reaches = (at: Remote | null, host: string) => !!seenAt(seen.value.by, at).address || (at ? at.server === host : onThisComputer(host));
/** The hub as a server reaches it, if it can. */
function hubFrom(host: string | null): string | null {
  const { at } = remote.value;
  return monitors.value.address ?? (!at ? location.origin : host === null || at.server === host ? `http://127.0.0.1:${at.port}` : null);
}
const local = (address: string) => /^https?:\/\/(localhost|127\.|\[::1\])/.test(address.trim());
function SetUp({ host }: { host: string }) {
  const h = find("host", host)!.value;
  const [address, set] = useState(hubFrom(host) ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [security, setSecurity] = useState(true);
  const [containers, setContainers] = useState(() => { const w = watchOf(host)?.monitor; return w?.kind === "server" && !!w.containers; });
  const go = async () => {
    setBusy(true);
    setError("");
    try {
      // What matters for security is mostly readable by the administrator only.
      if (security && !server(host).view.value.root && !(await server(host).setRoot(true))) return setBusy(false);
      const id = await watchServer(host, address, security, containers);
      closeDialog();
      showMonitor(id);
      toast(`${title(h)} is being watched`, { kind: "ok" });
    } catch (e) {
      setError((e as Error).message);
      setBusy(false);
    }
  };
  return (
    <Dialog title={`Watch ${title(h)}`} onClose={closeDialog} onSubmit={() => void go()} foot={<><Button onClick={closeDialog}>Cancel</Button><Button kind="primary" type="submit" disabled={busy || !/^https?:\/\/./.test(address.trim())}>{busy ? "Setting up…" : "Set up over SSH"}</Button></>}>
      <p>A small shell script is put on this server and runs every minute as <b>{h.username || "the user who logs in"}</b>. It sends how busy the processor, memory, disks and network are, and the server's name and system.</p>
      <p className="soft">It sends no logs, file names or passwords, and nobody can log in through it. Deleting the monitor removes the script again.</p>
      <Switch label="Watch its security too" hint="Runs as the administrator. Also sends who logged in and from where, the names of users, fingerprints of keys and open ports. You hear about a new login and about changes to users, keys, ports and the SSH server." value={security} onChange={setSecurity} />
      <Switch label="Watch its containers too" hint="Also sends the names and states of its Docker or Podman containers. You hear when one that ran stops, keeps restarting or fails its health check." value={containers} onChange={setContainers} />
      <Input label="Your hub, as this server reaches it" value={address} onChange={set} mono error={error ? sentence(error) + "." : null} hint="Use the address with your domain once the hub runs on a machine of its own." />
      {local(address) && remote.value.at?.server !== host && !onThisComputer(host) && <p className="note warn"><CircleAlert size={18} aria-hidden /><span>This address means “this computer” to every machine, so {title(h)} would look for the hub on itself.</span></p>}
    </Dialog>
  );
}

export function Monitor() {
  const { list, open, tab, problem } = useStore(monitors, (m) => m);
  const editor = useStore(monitorEditing, (e) => e.now);
  const at = useStore(remote, (r) => r.at);
  const waits = useStore(remote, waitsNow);
  const inApp = useStore(here, (h) => !!h.now);
  const answers = !!list && !problem;
  const hub = at?.server ?? "";
  useItems("host");
  useEffect(() => void refreshMonitors(), []);
  useEffect(() => { if (answers) void refreshChannels().then(lookHere).catch(report); }, [at, answers]);
  const one = list?.find((m) => m.id === open);
  return (
    <div className="split">
      <div className="page dash">
        {one ? <Detail key={`${hub} ${one.id}`} m={one} /> : (
          <>
            <Header name="Monitor"><span className="grow" />{tab === "monitors" && !!list?.length && <Button kind="primary" icon={Plus} onClick={(e) => openMenu(menuAt(e, newMonitor()))}>New monitor</Button>}</Header>
            {inApp && <HubBar />}
            <div className="dashtabs" role="tablist" aria-label="Monitor">{tabs.map((t) => <button key={t.id} type="button" role="tab" aria-selected={t.id === tab} onClick={() => monitors.set({ tab: t.id })}>{t.name}</button>)}</div>
            {problem && <div className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span className="grow">{sentence(problem).replace(/\.?$/, ".")} What you see may be old; the hub itself goes on watching if it runs.</span>{waits && <Button tight onClick={() => { tryAgain(); void refreshMonitors(); }}>Try again</Button>}</div>}
            {tab === "monitors" && (list ? <List key={hub} list={list} /> : !problem && <div className="empty"><Spinner /></div>)}
            {tab === "notifications" && <Notifications />}
            {tab === "status" && <StatusPage key={hub} />}
          </>
        )}
      </div>
      {editor && <MonitorEditor key={editor.id ?? editor.draft.kind} />}
    </div>
  );
}

function Nudge() {
  const device = useStore(thisDevice, (h) => h.state);
  const channels = useStore(monitors, (m) => m.channels);
  if (!channels || channels.some((c) => c.on)) return null;
  return <div className="note warn"><BellOff size={18} aria-hidden /><span className="grow">Nobody is told when something goes down. {device === "off" ? "Turn on messages for this device, or add another way." : "Add a way to reach you."}</span><Button tight onClick={() => monitors.set({ tab: "notifications" })}>Set up</Button></div>;
}
function List({ list }: { list: Watched[] }) {
  const [query, set] = useState("");
  const alone = useStore(here, (h) => !!h.now);
  const away = useStore(remote, (r) => !!r.at);
  if (!list.length)
    return (
      <Empty icon={HeartPulse} title="Know when something goes down" action={<div className="row wrap"><Button kind="primary" icon={Plus} onClick={(e) => openMenu(menuAt(e, newMonitor()))}>New monitor</Button>{alone && !away && <Button icon={ServerIcon} onClick={chooseServer}>Install on a server</Button>}</div>}>
        The hub checks your websites, ports and servers around the clock and sends a message to your devices, also while this app is closed. The hub has to know what to check, so these addresses are not encrypted like your vault.
      </Empty>
    );
  const down = list.filter((m) => m.state === "down");
  const odd = list.filter((m) => m.state !== "down" && (m.troubles.length || m.state === "unsure"));
  const watched = list.filter((m) => m.state !== "paused").length;
  const q = query.toLowerCase();
  const shown = list.filter((m) => !q || `${m.name} ${target(m)} ${kinds[m.kind].name}`.toLowerCase().includes(q));
  return (
    <>
      <div className={"verdict " + (down.length ? "bad" : odd.length ? "warn" : watched ? "ok" : "")} role="status">
        <span className="verdictmark" aria-hidden />
        <span className="grow"><b>{down.length ? (down.length === 1 ? `${down[0].name} is down` : `${down.length} of ${list.length} are down`) : odd.length ? (odd.length === 1 ? `${odd[0].name} needs a look` : `${odd.length} need a look`) : watched ? "Everything is up" : "Everything is paused"}</b>
          <span className="small soft">{down.length > 1 ? down.map((m) => m.name).join(", ") : down.length ? sentence(down[0].reason) : odd.length ? word(odd[0]) : `${count(watched, "thing")} watched`}</span></span>
        {list.length > 7 && <SearchField className="" value={query} onChange={set} placeholder="Filter" />}
      </div>
      <Nudge />
      <ul className="monitors">{shown.map((m) => {
        const last = m.beats.findLast((b) => b[2] !== null)?.[2];
        const { icon: Icon } = kinds[m.kind];
        return (
          <li key={m.id} onContextMenu={(e) => { e.preventDefault(); openMenu(menuAt(e, menu(m))); }}>
            <button type="button" onClick={() => showMonitor(m.id)}>
              <span className={"kindmark " + tone(m)}><Icon size={18} aria-hidden /></span>
              <span className="monitorname"><span className="cut name">{m.name}</span><span className={"cut small " + (m.state === "down" ? "bad" : m.troubles.length || m.state === "unsure" ? "warnink" : "faint")}>{m.state === "up" && !m.troubles.length ? target(m) || m.facts?.system || kinds[m.kind].name : m.state === "down" ? sentence(m.reason) : word(m)}</span></span>
              <Beats bars={ofChecks(m.beats, 60)} label={`${m.name}: ${m.beats.filter((b) => b[1] === 1).length} of the last ${m.beats.length} were fine`} />
              <span className="num monitorms">{m.kind === "server" ? (m.sample ? percent(m.sample.cpu.used) : "–") : last == null || m.state === "down" ? "–" : ms(last)}<span className="faint small">{m.kind === "server" ? "processor" : m.kind === "heartbeat" ? "" : "answer"}</span></span>
              <span className="num monitorup">{uptime(m.day)}<span className="faint small">24 hours</span></span>
            </button>
          </li>
        );
      })}</ul>
      {!shown.length && <p className="faint small">Nothing matches.</p>}
    </>
  );
}

const put = (m: Watched, change: object) => attempt(saveMonitor(m.id, { ...configOf(m), ...change }));
async function erase(m: Watched) {
  const host = m.kind === "server" ? find("host", m.host) : undefined;
  if (!(await confirm({ title: `Delete “${m.name}”?`, text: host ? "Its history is deleted, and the script is removed from the server over SSH." : "Its history is deleted too. This cannot be undone.", action: "Delete", danger: true }))) return;
  await attempt(removeMonitor(m.id));
  if (host) await forgetServer(host.id).catch(() => toast(`The script is still on ${m.name}, but nobody listens to it. To remove it, delete ~/.config/hub-agent there and its line in “crontab -e”.`, { kind: "bad" }));
}
function menu(m: Watched): MenuItem[] {
  const now = Date.now() / 1000;
  const morning = new Date();
  morning.setDate(morning.getDate() + 1);
  morning.setHours(8, 0, 0, 0);
  const host = m.kind === "server" ? find("host", m.host) : undefined;
  return [
    ...(m.kind === "heartbeat" || m.kind === "server" ? [] : [{ label: "Check now", icon: RefreshCw, disabled: m.paused, action: () => void checkNow(m.id) }]),
    ...(m.kind === "web" ? [{ label: "Open the website", icon: Globe, action: () => void window.open(m.url, "_blank", "noopener") }] : []),
    ...(host ? [{ label: "Dashboard", icon: Activity, action: () => showDashboard(host.id) }, { label: "Install the script again", icon: Wrench, action: () => setUpServer(host.id) }] : []),
    { label: m.paused ? "Go on watching" : "Pause", icon: m.paused ? Play : Pause, action: () => void put(m, { paused: !m.paused }) },
    { label: "Edit", icon: Pencil, action: () => editMonitor(m) },
    null,
    ...(m.quiet_until > now ? [{ label: "Send messages again", icon: BellRing, action: () => void put(m, { quiet_until: 0 }) }]
      : [{ title: "No messages for" }, { label: "One hour", icon: BellOff, action: () => void put(m, { quiet_until: Math.round(now + 3600) }) }, { label: "Until tomorrow at 8", icon: BellOff, action: () => void put(m, { quiet_until: Math.round(morning.getTime() / 1000) }) }]),
    null,
    { label: "Delete", icon: Trash2, danger: true, action: () => void erase(m) },
  ];
}

const what: Record<string, string> = { down: "Down", certificate: "Certificate", cpu: "Processor", memory: "Memory", disk: "Disk", updates: "Updates" };

function SecurityOf({ m, host }: { m: Watched; host?: string }) {
  const [v, set] = useState<SecurityWatch | null>(null);
  const newest = m.beats.at(-1)?.[0] ?? 0;
  const on = m.kind === "server" && !!m.security;
  useEffect(() => {
    let current = true;
    if (on) watcher<SecurityWatch>(`monitors/${m.id}/security`).then((x) => current && set(x), report);
    return () => void (current = false);
  }, [m.id, newest, on]);
  if (!on) return host ? <div className="note"><ShieldCheck size={18} aria-hidden /><span className="grow">Logins and changes to users, keys and open ports are not watched on this server.</span><Button tight onClick={() => setUpServer(host)}>Watch them too</Button></div> : null;
  if (!v) return null;
  const open = v.findings?.filter((f) => f.level !== "fine") ?? [];
  return (
    <>
      <div className="row"><h2 className="sectionhead grow">Security</h2>{host && <Button tight onClick={() => showDashboard(host, "security")}>Lock it better</Button>}</div>
      {!v.at ? <p className="faint small">Waiting for the first word from the server.</p> : <>
        <section className="chart"><header><h3>{open.length ? "To look at" : "Nothing to change"}</h3><span className="grow" /><span className="chartnote num">{v.failed_week ? `${count(v.failed_day, "wrong login")} in 24 hours, ${v.failed_week.toLocaleString()} in 7 days` : "No wrong logins in 7 days"}</span></header>
          {open.length > 0 && <Findings list={open} />}
        </section>
        <section className="chart"><header><h3>What changed</h3></header>
          <table className="table incidents"><thead><tr><th>When</th><th>What</th></tr></thead>
            <tbody>{v.events.map((e, i) => <tr key={i}><td className="nowrap num">{clock(e.at)}</td><td><span className={"dot " + levelKind[e.level]} /> <b>{e.title}</b> <span className="soft">{e.text}</span></td></tr>)}</tbody></table>
        </section>
      </>}
    </>
  );
}
const spans = [["3", "3 h"], ["24", "24 h"], ["168", "7 days"], ["720", "30 days"], ["8760", "1 year"]] as const;

function Detail({ m }: { m: Watched }) {
  const hours = useStore(span, (s) => s.hours);
  const [h, set] = useState<MonitorHistory | null>(null);
  const newest = m.beats.at(-1)?.[0] ?? 0;
  const changes = `${m.state} ${m.troubles.length}`;
  // Long spans hardly change; the short ones follow every check.
  useEffect(() => {
    let current = true;
    watcher<MonitorHistory>(`monitors/${m.id}/history?hours=${hours}&offset=${-new Date().getTimezoneOffset() * 60}`).then((v) => current && set(v), report);
    return () => void (current = false);
  }, [m.id, hours, hours > 24 ? 0 : newest, changes]);
  const calls = m.kind === "heartbeat" || m.kind === "server";
  const last = m.beats.findLast((b) => b[2] !== null)?.[2];
  const now = Date.now() / 1000;
  const host = m.kind === "server" ? find("host", m.host) : undefined;
  const days = useMemo(() => {
    const known = new Map(h?.days.map((d) => [new Date(d.at * 1000).toDateString(), d]));
    return Array.from({ length: 90 }, (_, i) => {
      const day = new Date();
      day.setDate(day.getDate() - 89 + i);
      const d = known.get(day.toDateString());
      const name = day.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
      if (!d || !(d.up + d.down)) return { state: null, title: `${name}: not watched` };
      const share = (d.up / (d.up + d.down)) * 100;
      return { state: share >= 99.9 ? 1 : share >= 95 ? 2 : 0, title: `${name}: ${uptime(share)} up` };
    });
  }, [h?.days]);
  const left = m.certificate ? (m.certificate.until - now) / 86400 : 0;
  const { icon: Icon } = kinds[m.kind];
  return (
    <>
      <header className="dashhead">
        <IconButton label="All monitors" icon={ArrowLeft} onClick={() => showMonitor(null)} />
        <span className={"kindmark " + tone(m)}><Icon size={18} aria-hidden /></span>
        <span className="grow"><h1 className="cut">{m.name}</h1><span className="cut small faint">{target(m) ? <>{kinds[m.kind].name} <span className="mono">{target(m)}</span></> : kinds[m.kind].name}</span></span>
        {!calls && <Button icon={RefreshCw} disabled={m.paused} onClick={() => void checkNow(m.id)}>Check now</Button>}
        {host && <Button icon={Activity} onClick={() => showDashboard(host.id)}>Dashboard</Button>}
        <IconButton label="Edit" icon={Pencil} onClick={() => editMonitor(m)} />
        <IconButton label="More" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, menu(m)))} />
      </header>
      <div className={"verdict " + tone(m)} role="status"><span className="verdictmark" aria-hidden /><span className="grow"><b>{m.troubles.length && m.state === "up" ? "Up, but needs a look" : word(m)}</b>
        <span className="small soft">{m.state === "down" || m.state === "unsure" ? `${sentence(m.reason)}.` : m.troubles.length ? m.troubles.map((t) => sentence(t.reason)).join(" ") : m.state === "paused" ? "Nothing is checked, and nobody is told." : m.beats.length ? `Last ${calls ? "heard" : "checked"} ${ago(newest)}, ${m.kind === "heartbeat" ? "expected" : m.kind === "server" ? "tells" : "looks"} every ${every(m.every)}.` : `Expected every ${every(m.every)}.`}{m.quiet_until > now && ` No messages until ${clock(m.quiet_until)}.`}</span></span>
        <Beats bars={ofChecks(m.beats, 60)} label="The last checks" large />
      </div>
      {m.kind === "heartbeat" && <CallHere m={m} />}
      {m.kind === "server" && m.state === "waiting" && !host && <div className="note"><Unplug size={18} aria-hidden /><span>The host this monitor belongs to is not in this vault any more.</span></div>}
      <div className="tiles">
        {m.kind === "server" && m.sample ? <>
          <Tile name="Processor" value={percent(m.sample.cpu.used)} detail={`Load ${m.sample.load.map((l) => l.toFixed(2)).join("  ")}`}><Meter share={m.sample.cpu.used} label="Processor" warn={80} bad={95} /></Tile>
          <Tile name="Memory" value={percent((m.sample.memory.used / (m.sample.memory.total || 1)) * 100)} detail={`${bytes(m.sample.memory.used)} of ${bytes(m.sample.memory.total)}`}><Meter share={(m.sample.memory.used / (m.sample.memory.total || 1)) * 100} label="Memory" warn={85} bad={95} /></Tile>
          <Tile name="Up, last 24 hours" value={uptime(h?.uptime.day)} detail={m.facts?.system} />
        </> : !calls && <Tile name="Answer time" value={last == null ? "–" : ms(last)} detail="at the last answer" />}
        {!(m.kind === "server" && m.sample) && <Tile name="Up, last 24 hours" value={uptime(h?.uptime.day)} />}
        <Tile name="Up, last 30 days" value={uptime(h?.uptime.month)} />
        {m.certificate ? <Tile name="Certificate" value={left > 0 ? count(Math.floor(left), "day") : "Ended"} state={left < 7 ? "bad" : left < 14 ? "warn" : undefined} detail={<span className="cut" title={m.certificate.issuer}>left, from {m.certificate.issuer}</span>} /> : <Tile name="Up, last year" value={uptime(h?.uptime.year)} />}
      </div>
      <section className="chart"><header><h3>Last 90 days</h3><span className="grow" /><span className="chartnote">{h && uptime(h.uptime.quarter)} up</span></header><Beats bars={days} label={`Up ${uptime(h?.uptime.quarter)} of the last 90 days`} large /></section>
      {m.kind !== "heartbeat" && (
        <div className="row"><h2 className="sectionhead grow">History</h2>
          <Segments label="Time" value={String(hours) as "24"} onChange={(v) => span.set({ hours: Number(v) })} options={spans.map(([value, label]) => ({ value: value as "24", label }))} /></div>
      )}
      {!h ? <div className="empty"><Spinner /></div> : m.kind === "server" ? <ServerCharts h={h} /> : m.kind !== "heartbeat" && (
        <Chart title="Answer time" height={190} times={h.points.map((p) => p.at)} format={ms} series={[{ name: "Average", color: "var(--chart-1)", values: h.points.map((p) => p.ms) }]}
          more={(i) => [["slowest", h.points[i].slowest === null ? "–" : ms(h.points[i].slowest!)], ["failed", `${h.points[i].down} of ${h.points[i].up + h.points[i].down}`]]} />
      )}
      {m.kind === "server" && m.containers && <Containers report={m.container_report} host={host?.id} />}
      <SecurityOf m={m} host={host?.id} />
      {h && <section className="chart"><header><h3>What happened</h3></header>
        {!h.incidents.length ? <p className="faint small">Nothing went wrong so far.</p> : (
          <table className="table incidents"><thead><tr><th>When</th><th>What</th><th className="right">For</th></tr></thead>
            <tbody>{h.incidents.map((i) => <tr key={`${i.kind}${i.began}`}><td className="nowrap num">{clock(i.began)}</td><td><span className={"dot " + (i.ended ? "" : i.kind === "down" ? "bad" : "warn")} /> <b>{what[i.kind] ?? (i.kind.startsWith("container") ? "Container" : i.kind)}</b> <span className="soft">{sentence(i.reason)}</span></td><td className="right num nowrap">{i.ended ? duration(i.ended - i.began) : "still"}</td></tr>)}</tbody></table>
        )}</section>}
    </>
  );
}
export function every(s: number): string {
  if (s < 120) return s === 60 ? "minute" : `${s} seconds`;
  if (s < 7200) return s === 3600 ? "hour" : `${Math.round(s / 60)} minutes`;
  return s < 172800 ? (s === 86400 ? "day" : `${Math.round(s / 3600)} hours`) : `${Math.round(s / 86400)} days`;
}
function ServerCharts({ h }: { h: MonitorHistory }) {
  const n = h.numbers;
  const times = n.map((x) => x.at);
  const one = (k: "cpu" | "memory" | "disk" | "load", top?: "cpu_top" | "memory_top") => ({ times, series: [{ name: "In use", color: "var(--chart-1)", values: n.map((x) => x[k]) }], more: top && ((i: number): [string, string][] => [["at most", percent(n[i][top])]]) });
  return (
    <div className="charts">
      <Chart title="Processor" max={100} format={percent} {...one("cpu", "cpu_top")} />
      <Chart title="Memory" max={100} format={percent} {...one("memory", "memory_top")} />
      <Chart title="Fullest disk" max={100} format={percent} {...one("disk")} />
      <Chart title="Network" form="line" times={times} format={rate} series={[{ name: "In", color: "var(--chart-1)", values: n.map((x) => x.received) }, { name: "Out", color: "var(--chart-2)", values: n.map((x) => x.sent) }]} />
    </div>
  );
}
function Containers({ report, host }: { report?: ContainerReport | null; host?: string }) {
  const dot = (c: Container) => (c.state !== "running" ? (c.state === "exited" || c.state === "dead" || c.state === "restarting" ? "warn" : "") : c.status.includes("(unhealthy)") ? "warn" : "ok");
  return (
    <section className="chart"><header><h3>Containers</h3></header>
      {!report ? <div className="row"><p className="faint small grow">Waiting for the server to send them, which takes up to two minutes. If nothing comes, its script is older than this setting: put it on the server again.</p>{host && <Button tight onClick={() => setUpServer(host)}>Put it on again</Button>}</div>
        : report.kind === "missing" ? <p className="faint small">Neither Docker nor Podman is on this server.</p>
        : report.kind === "closed" ? <p className="faint small">The user the monitor runs as may not use Docker.</p>
        : !report.list.length ? <p className="faint small">There are no containers on this server.</p>
        : <table className="table incidents"><thead><tr><th>Name</th><th>State</th></tr></thead>
          <tbody>{report.list.map((c) => <tr key={c.name}><td className="mono cut">{c.name}</td><td><span className={"dot " + dot(c)} /> <span className="soft">{c.status || c.state}</span></td></tr>)}</tbody></table>}
    </section>
  );
}
function CallHere({ m }: { m: Watched }) {
  const url = `${hubFrom(null)}/api/beat/${m.token}`;
  const line = `curl -fsS -m 10 --retry 3 -o /dev/null ${url}`;
  return (
    <section className="chart">
      <header><h3>Call this address when the job is done</h3></header>
      <div className="row"><code className="mono grow cut callhere" title={line}>{line}</code><Button tight icon={Copy} onClick={() => void copy(line)}>Copy</Button></div>
      <p className="small faint"><SquareTerminal size={13} aria-hidden /> For a backup, put it at the end: <span className="mono">backup.sh && curl …</span> Then no call comes when the backup fails. Anyone who knows the address can call it.</p>
    </section>
  );
}
