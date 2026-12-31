import { ArrowDown, ArrowDownUp, Box, CalendarClock, ChevronDown, ChevronRight, Clipboard, Download, Ellipsis, Eraser, FileSearch, HardDrive, HeartPulse, Layers, LayoutGrid, Pause, Play, RefreshCw, RotateCw, Search, Square, Star, WrapText, type LucideIcon } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ago, attempt, bytes, confirm, copy, count, isMac, openMenu, save, toast } from "../app/core";
import { dash, type Server } from "../app/servers";
import { Store, useStore } from "../app/store";
import type { ContainerHost, ContainerUse, LogLevel, LogLine, LogSource, PowerAction } from "../core/types";
import { Button, Empty, IconButton, menuAt, SearchField, Spinner } from "../ui";
import { Tile } from "../ui/charts";
import { AsRoot, percent, rate } from "./Dashboard";

/** What the engine said at one moment; `at` is this device's clock in unix seconds. */
interface Point { at: number; host: ContainerHost }
interface Watched { points: Point[]; error: string; turn: number }
/** About six minutes, read every five seconds. */
const POINTS = 72;
const watched = new Map<string, Store<Watched>>();
const watchOf = (host: string) => {
  let w = watched.get(host);
  if (!w) watched.set(host, (w = new Store<Watched>({ points: [], error: "", turn: 0 })));
  return w;
};

function useContainers(s: Server) {
  const w = watchOf(s.host);
  const root = useStore(s.view, (v) => v.root);
  const v = useStore(w, (v) => v);
  useEffect(() => {
    let on = true;
    let timer = 0;
    const read = async () => {
      clearTimeout(timer);
      try {
        const host = await (await s.link()).containers();
        const at = Date.now() / 1000;
        if (on) w.set((v) => ({ points: [...v.points, { at, host }].slice(-POINTS), error: "" }));
      } catch (e) {
        if (on) w.set({ error: (e as Error).message });
      }
      // Measuring takes the engine a second or two, so asking more often helps nobody.
      if (on) timer = window.setTimeout(read, document.hidden ? 20_000 : 4_000);
    };
    void read();
    return () => { on = false; clearTimeout(timer); };
  }, [s, root, v.turn]);
  return { ...v, again: () => w.set((v) => ({ turn: v.turn + 1 })) };
}

/** Each moment's numbers of one container, with the amounts turned into rates. */
function historyOf(points: Point[], name: string) {
  const of = points.map((p) => ({ at: p.at, c: p.host.containers.find((c) => c.name === name) ?? null }));
  const per = (k: "received" | "sent" | "read" | "written") => of.map((x, i) => {
    const a = of[i - 1];
    const [now, then] = [x.c?.[k], a?.c?.[k]];
    return a && now != null && then != null && now >= then ? (now - then) / (x.at - a.at) : null;
  });
  return { cpu: of.map((x) => x.c?.cpu ?? null), memory: of.map((x) => x.c?.memory ?? null), received: per("received"), sent: per("sent"), read: per("read"), written: per("written") };
}
const minutes = (points: Point[]) => Math.max(1, Math.round(((points.at(-1)?.at ?? 0) - (points[0]?.at ?? 0)) / 60));
const sum = (list: ContainerUse[], k: "cpu" | "memory") => list.reduce((a, c) => a + (c[k] ?? 0), 0);
const last = <T,>(l: (T | null)[]) => [...l].reverse().find((x) => x !== null) ?? null;
const summary = (values: (number | null)[]) => {
  const v = values.filter((x): x is number => x !== null);
  return v.length ? { average: v.reduce((a, b) => a + b, 0) / v.length, peak: Math.max(...v) } : null;
};

export function Spark({ values, max, color = "var(--chart-1)", label }: { values: (number | null)[]; max?: number; color?: string; label?: string }) {
  const [w, h] = [120, 30];
  const v = values.map((x) => x ?? 0);
  // Room above the highest point, so a steady line does not look like the most there is.
  const top = Math.max(max ?? 0, Math.max(...v) * 1.25) || 1;
  const pts = v.map((x, i) => `${v.length > 1 ? ((i / (v.length - 1)) * w).toFixed(1) : w},${(h - 1 - (x / top) * (h - 3)).toFixed(1)}`);
  return (
    <svg className="spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" role={label ? "img" : undefined} aria-label={label} aria-hidden={!label}>
      {v.length > 1 && values.some((x) => x !== null) && <>
        <path d={`M0,${h} L${pts.join(" L")} L${w},${h} Z`} fill={color} fillOpacity={0.14} />
        <polyline points={pts.join(" ")} fill="none" stroke={color} strokeWidth={1.5} vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
      </>}
    </svg>
  );
}

const exitCode = (c: ContainerUse) => Number(/^Exited \((\d+)\)/.exec(c.status)?.[1] ?? 0);
export const tone = (c: ContainerUse) =>
  c.health === "unhealthy" || c.state === "dead" || (c.state === "exited" && exitCode(c) !== 0) ? "bad" : c.state === "running" ? (c.health === "starting" ? "warn" : "ok") : c.state === "restarting" || c.state === "paused" ? "warn" : "";
const stateName: Record<string, string> = { running: "Running", exited: "Stopped", paused: "Paused", restarting: "Restarting", created: "Not started", dead: "Failed", removing: "Being removed" };
const healthName = { healthy: "Healthy", unhealthy: "Unhealthy", starting: "Health check starting" };
/** Compose puts the project in front of every name, which says nothing under the project's heading. */
const shortName = (c: ContainerUse) => (c.project && /^[-_]/.test(c.name.slice(c.project.length, c.project.length + 1)) && c.name.startsWith(c.project) ? c.name.slice(c.project.length + 1) : c.name);

const pinned = new Store<Record<string, string[]>>(JSON.parse(localStorage.getItem("pinnedContainers") ?? "{}"));
pinned.subscribe(() => localStorage.setItem("pinnedContainers", JSON.stringify(pinned.value)));
const togglePin = (host: string, name: string) => pinned.set((p) => {
  const now = p[host] ?? [];
  return { [host]: now.includes(name) ? now.filter((n) => n !== name) : [...now, name] };
});
const folded = new Store<Record<string, boolean>>({});
/** The same empty list each time, or React reads the store again and again. */
const none: string[] = [];

const shown = (source: LogSource | null): string[] | null => (source?.type === "container" ? [source.name] : source?.type === "containers" ? source.names : null);
const open = (names: string[] | null) => dash.set({ source: !names ? null : names.length === 1 ? { type: "container", name: names[0] } : { type: "containers", names } });

export function Containers({ s }: { s: Server }) {
  const { points, error, again } = useContainers(s);
  const source = useStore(dash, (d) => d.source);
  const now = points.at(-1)?.host;
  if (!now) return error ? <Empty icon={Box} title="The containers could not be read" action={<Button icon={RefreshCw} onClick={again}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Asking Docker about its containers…</p></div>;
  if (!now.engine) return <Empty icon={Box} title="No containers here">Neither Docker nor Podman is on this server.</Empty>;
  const names = shown(source);
  return (
    <>
      {now.closed && <AsRoot s={s}>This user may not ask {now.engine === "podman" ? "Podman" : "Docker"} about its containers.</AsRoot>}
      {error && <div className="note bad" role="alert"><span className="grow">{error}</span><Button tight icon={RefreshCw} onClick={again}>Read again</Button></div>}
      <div className="ctr">
        <Side s={s} host={now} names={names} />
        <div className="ctrmain">
          {names ? <Watch key={names.join("\n")} s={s} names={names} points={points} again={again} /> : <Overview host={now} points={points} />}
        </div>
      </div>
    </>
  );
}

function Side({ s, host, names }: { s: Server; host: ContainerHost; names: string[] | null }) {
  const [query, set] = useState("");
  const pins = useStore(pinned, (p) => p[s.host] ?? none);
  const fold = useStore(folded, (f) => f);
  const q = query.trim().toLowerCase();
  const list = host.containers.filter((c) => !q || `${c.name} ${c.image} ${c.project}`.toLowerCase().includes(q));
  const groups = new Map<string, ContainerUse[]>();
  for (const c of list) groups.set(c.project, [...(groups.get(c.project) ?? []), c]);
  const order = [...groups.keys()].sort((a, b) => (!a ? 1 : !b ? -1 : a.localeCompare(b)));
  const one = names?.length === 1 ? names[0] : null;
  const row = (c: ContainerUse, short: boolean) => (
    <li key={c.id} className={"ctritem" + (one === c.name ? " on" : "")}>
      <button type="button" className="ctrpick" aria-current={one === c.name || undefined} onClick={() => open([c.name])} title={`${c.name}\n${c.image}\n${c.status}`}>
        <span className={"dot " + tone(c)} />
        <span className="cut grow">{short ? shortName(c) : c.name}</span>
        {c.health && <HeartPulse size={13} className={c.health === "healthy" ? "ok" : c.health === "unhealthy" ? "bad" : "warn"} aria-label={healthName[c.health]} />}
      </button>
      <IconButton tight label={pins.includes(c.name) ? `Unpin ${c.name}` : `Pin ${c.name}`} icon={Star} className={"ctrstar" + (pins.includes(c.name) ? " pinned" : "")} onClick={() => togglePin(s.host, c.name)} />
    </li>
  );
  const pinnedList = list.filter((c) => pins.includes(c.name));
  return (
    <nav className="ctrside" aria-label="Containers">
      <SearchField className="small" value={query} onChange={set} placeholder="Filter containers" />
      <button type="button" className={"ctrpick ctrhome" + (!names ? " on" : "")} aria-current={!names || undefined} onClick={() => open(null)}>
        <LayoutGrid size={15} aria-hidden /><span className="grow">All containers</span><span className="faint small num">{host.containers.length}</span>
      </button>
      {pinnedList.length > 0 && (
        <section><h3 className="ctrgroup"><Star size={12} aria-hidden /><span className="grow">Pinned</span></h3><ul>{pinnedList.map((c) => row(c, false))}</ul></section>
      )}
      {order.map((p) => {
        const of = groups.get(p)!;
        const key = s.host + "\n" + p;
        const closed = fold[key] && !q;
        const all = of.map((c) => c.name);
        const merged = names && names.length > 1 && names.join("\n") === all.join("\n");
        return (
          <section key={p || "-"}>
            <h3 className={"ctrgroup" + (merged ? " on" : "")}>
              <button type="button" className="row grow" aria-expanded={!closed} onClick={() => folded.set({ [key]: !closed })}>
                {closed ? <ChevronRight size={13} aria-hidden /> : <ChevronDown size={13} aria-hidden />}
                <span className="cut grow">{p || "Without Compose"}</span>
                <span className="num faint">{of.filter((c) => c.state === "running").length}/{of.length}</span>
              </button>
              {of.length > 1 && <IconButton tight label={`Show the logs of all of ${p || "these"} together`} icon={Layers} onClick={() => open(all)} />}
            </h3>
            {!closed && <ul>{of.map((c) => row(c, !!p))}</ul>}
          </section>
        );
      })}
      {!list.length && <p className="small faint ctrnone">No container matches.</p>}
    </nav>
  );
}

type Sort = "name" | "state" | "created" | "cpu" | "memory";
const sorting = new Store<{ by: Sort; up: boolean }>({ by: "name", up: true });

function Overview({ host, points }: { host: ContainerHost; points: Point[] }) {
  const { by, up } = useStore(sorting, (v) => v);
  const all = host.containers;
  const running = all.filter((c) => c.state === "running");
  const cpu = points.map((p) => sum(p.host.containers, "cpu") / (p.host.cpus || 1));
  const memory = points.map((p) => sum(p.host.containers, "memory"));
  const [c, m] = [summary(cpu), summary(memory)];
  const bad = all.filter((c) => tone(c) === "bad").length;
  const value = (c: ContainerUse): string | number => (by === "name" ? c.name : by === "state" ? (stateName[c.state] ?? c.state) + (c.health ?? "") : by === "created" ? (c.created ?? 0) : by === "cpu" ? (c.cpu ?? -1) : (c.memory ?? -1));
  const list = [...all].sort((a, b) => {
    const [x, y] = [value(a), value(b)];
    return (typeof x === "string" ? x.localeCompare(y as string) : x - (y as number)) * (up ? 1 : -1);
  });
  const head = (k: Sort, name: string, className = "") => (
    <th className={className} aria-sort={by === k ? (up ? "ascending" : "descending") : undefined}>
      <button type="button" className="ctrsort" onClick={() => sorting.set({ by: k, up: by === k ? !up : k === "name" || k === "state" })}>{name}{by === k && (up ? " ↑" : " ↓")}</button>
    </th>
  );
  const engine = host.engine === "podman" ? "Podman" : "Docker";
  return (
    <>
      <div className="tiles">
        <Tile name="Containers" value={`${running.length} of ${all.length}`} state={bad ? "bad" : undefined} detail={bad ? `${count(bad, "has a problem", "have a problem")}` : "running"} />
        <Tile name={engine} value={host.version || "–"} detail={`${count(host.cpus, "processor")}, ${bytes(host.memory)}`} />
        <Tile name="Processor" value={percent(cpu.at(-1) ?? 0)} detail={c ? `average ${percent(c.average)}, peak ${percent(c.peak)}` : "of the whole server"}><Spark values={cpu} max={5} label="Processor over the last minutes" /></Tile>
        <Tile name="Memory" value={bytes(memory.at(-1) ?? 0)} detail={m ? `average ${bytes(Math.round(m.average))}, peak ${bytes(m.peak)}` : `of ${bytes(host.memory)}`}><Spark values={memory} color="var(--chart-3)" label="Memory over the last minutes" /></Tile>
      </div>
      <section className="chart">
        <header><h3>Containers</h3><span className="chartnote num">{all.length}</span><span className="grow" /><span className="chartnote">{minutes(points) < 2 ? "The last minute" : `The last ${minutes(points)} minutes`}</span></header>
        <table className="table ctrtable">
          <thead><tr>{head("name", "Name")}{head("state", "State")}{head("created", "Created", "opt")}{head("cpu", "Processor")}{head("memory", "Memory", "opt")}</tr></thead>
          <tbody>{list.map((c) => {
            const h = historyOf(points, c.name);
            return (
              <tr key={c.id} className="ctrrow" onClick={() => open([c.name])}>
                <td><button type="button" className="ctrname" onClick={(e) => (e.stopPropagation(), open([c.name]))}><span className={"dot " + tone(c)} /><span className="col" style={{ gap: 0 }}><span className="cut">{c.name}</span><span className="cut faint small">{c.project ? `${c.project}, ` : ""}{c.image}</span></span></button></td>
                <td><span className={"chip " + tone(c)}>{c.health && c.state === "running" ? healthName[c.health] : (stateName[c.state] ?? c.state)}</span><span className="cut faint small">{c.status}</span></td>
                <td className="opt small soft">{c.created ? ago(c.created) : ""}</td>
                <td><span className="ctruse"><Spark values={h.cpu} max={5} /><span className="num small">{c.cpu === null ? "–" : percent(c.cpu)}</span></span></td>
                <td className="opt"><span className="ctruse"><Spark values={h.memory} color="var(--chart-3)" max={c.memory_limit ?? undefined} /><span className="num small">{c.memory === null ? "–" : bytes(c.memory)}</span></span></td>
              </tr>
            );
          })}</tbody>
        </table>
      </section>
    </>
  );
}

const levels: { id: LogLevel; name: string }[] = [{ id: "error", name: "Errors" }, { id: "warning", name: "Warnings" }, { id: "info", name: "Information" }, { id: "debug", name: "Debugging" }];
interface Look { wrap: boolean; dates: boolean }
const looks = new Store<Look>({ wrap: true, dates: true, ...JSON.parse(localStorage.getItem("containerLog") ?? "{}") });
looks.subscribe(() => localStorage.setItem("containerLog", JSON.stringify(looks.value)));
const kept = 5000;
let serial = 0;

function Watch({ s, names, points, again }: { s: Server; names: string[]; points: Point[]; again: () => void }) {
  const now = points.at(-1)!.host;
  const list = names.map((n) => now.containers.find((c) => c.name === n)).filter((c): c is ContainerUse => !!c);
  const one = names.length === 1 ? (list[0] ?? null) : null;
  const project = new Set(list.map((c) => c.project)).size === 1 ? list[0]?.project : "";
  const source: LogSource = names.length === 1 ? { type: "container", name: names[0] } : { type: "containers", names };
  const pins = useStore(pinned, (p) => p[s.host] ?? none);
  const act = async (action: PowerAction) => {
    const what = one ? one.name : `all ${list.length} containers`;
    if (action !== "start" && !(await confirm({ title: `${action === "stop" ? "Stop" : "Restart"} ${what}?`, text: action === "stop" ? "Whoever uses it now is cut off." : "It is away for a moment.", action: action === "stop" ? "Stop" : "Restart", danger: action === "stop" }))) return;
    const link = await attempt(s.link());
    if (!link) return;
    for (const c of list) if ((await attempt(link.container(c.name, action))) === undefined) return again();
    toast(`${one ? one.name : project || "The containers"} ${action === "stop" ? "stopped" : action === "start" ? "started" : "restarted"}`, { kind: "ok" });
    again();
  };
  const running = list.some((c) => c.state === "running");
  const sumOf = (k: keyof ReturnType<typeof historyOf>) => {
    const each = names.map((n) => historyOf(points, n)[k]);
    return points.map((_, i) => (each.every((e) => e[i] === null) ? null : each.reduce((a, e) => a + (e[i] ?? 0), 0)));
  };
  const cpu = sumOf("cpu");
  const memory = sumOf("memory");
  const limit = one?.memory_limit ?? now.memory;
  return (
    <>
      <header className="ctrhead">
        <div className="col grow" style={{ gap: 6 }}>
          <div className="row">
            {one && <IconButton tight label={pins.includes(one.name) ? "Unpin" : "Pin"} icon={Star} className={"ctrstar" + (pins.includes(one.name) ? " pinned" : "")} onClick={() => togglePin(s.host, one.name)} />}
            {!one && <Layers size={18} className="soft" aria-hidden />}
            <h2 className="cut">{one ? one.name : project ? `All of ${project}` : `${list.length} containers`}</h2>
            {one ? <span className={"chip " + tone(one)}>{one.health && one.state === "running" ? healthName[one.health] : (stateName[one.state] ?? one.state)}</span>
              : <span className="chip">{list.filter((c) => c.state === "running").length} of {list.length} running</span>}
          </div>
          <div className="row wrap small soft ctrfacts">
            {one ? <>
              <span className="chip mono" title="Image">{one.image}</span>
              <span>{one.status}</span>
              {one.created && <span>Created {ago(one.created)}</span>}
              {one.ports && <span className="mono cut" title={one.ports}>{one.ports}</span>}
            </> : list.map((c) => <button key={c.name} type="button" className="chip ctrjump" onClick={() => open([c.name])}><span className={"dot " + tone(c)} />{shortName(c)}</button>)}
          </div>
        </div>
        <div className="ctrstats">
          <Stat icon={ArrowDownUp} name="Network" lines={[`↓ ${rate(last(sumOf("received")) ?? 0)}`, `↑ ${rate(last(sumOf("sent")) ?? 0)}`]} />
          <Stat icon={HardDrive} name="Disk" lines={[`read ${rate(last(sumOf("read")) ?? 0)}`, `written ${rate(last(sumOf("written")) ?? 0)}`]} />
          <div className="ctrcard"><span className="small soft">Processor</span><span className="num"><b>{percent(last(cpu) ?? 0)}</b> <span className="faint small">of {count(now.cpus, "processor")}</span></span><Spark values={cpu} max={5} label="Processor over the last minutes" /></div>
          <div className="ctrcard"><span className="small soft">Memory</span><span className="num"><b>{bytes(last(memory) ?? 0)}</b> <span className="faint small">of {bytes(limit)}</span></span><Spark values={memory} color="var(--chart-3)" max={limit} label="Memory over the last minutes" /></div>
        </div>
        <div className="row ctracts">
          {running ? <>
            <Button tight icon={RotateCw} onClick={() => void act("restart")}>Restart</Button>
            <IconButton tight label="Stop" icon={Square} onClick={() => void act("stop")} />
          </> : <Button tight icon={Play} onClick={() => void act("start")}>Start</Button>}
        </div>
      </header>
      <ContainerLog key={JSON.stringify(source)} s={s} source={source} merged={names.length > 1} names={list} />
    </>
  );
}
function Stat({ icon: Icon, name, lines }: { icon: LucideIcon; name: string; lines: string[] }) {
  return <div className="ctrcard"><span className="row small soft"><Icon size={13} aria-hidden />{name}</span>{lines.map((l) => <span key={l} className="num small">{l}</span>)}</div>;
}

const full = new Intl.DateTimeFormat(undefined, { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit" });
const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const tags = ["--tag-blue", "--tag-purple", "--tag-green", "--tag-orange", "--tag-yellow", "--tag-red", "--tag-gray"];
const colorOf = (name: string) => `var(${tags[[...name].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7) % tags.length]})`;
/** These say again what the dot and the time already say. */
const said = new Set(["level", "lvl", "severity", "time", "ts", "timestamp", "@timestamp", "t"]);
const message = new Set(["msg", "message"]);

function Found({ text, find }: { text: string; find: string }) {
  if (!find) return <>{text}</>;
  const parts: ReactNode[] = [];
  const low = text.toLowerCase();
  let from = 0;
  for (let at = low.indexOf(find); at >= 0 && parts.length < 40; at = low.indexOf(find, from)) {
    parts.push(text.slice(from, at), <mark key={at}>{text.slice(at, at + find.length)}</mark>);
    from = at + find.length;
  }
  parts.push(text.slice(from));
  return <>{parts}</>;
}
const pretty = (line: LogLine) => {
  const at = line.text.search(/[{[]/);
  if (at < 0) return null;
  try { return line.text.slice(0, at) + JSON.stringify(JSON.parse(line.text.slice(at)), null, 2); } catch { return null; }
};

const Line = memo(function Line({ line, find, merged, dates, short }: { line: LogLine; find: string; merged: boolean; dates: boolean; short: string }) {
  const [open, set] = useState(false);
  const toggle = () => { if (getSelection()?.isCollapsed ?? true) set(!open); };
  const msg = line.fields.find((f) => message.has(f.key));
  const rest = line.fields.filter((f) => f !== msg && !(said.has(f.key) && (f.key.startsWith("l") || f.key === "severity" || line.at)));
  return (
    <div className={"cline " + line.level + (open ? " open" : "") + (line.stream === "err" ? " stderr" : "")} onClick={toggle}>
      <span className="ctime" title={line.at ? new Date(line.at * 1000).toString() : undefined}>{line.at ? (dates ? full : clock).format(line.at * 1000) : ""}</span>
      <i className={"clevel " + line.level} title={levels.find((l) => l.id === line.level)?.name} />
      {merged && line.container && <span className="ctag" style={{ color: colorOf(line.container) }} title={line.container}>{short}</span>}
      <span className="ctext">
        {line.stream === "err" && <span className="cerr" title="Written to the error output">err</span>}
        {line.fields.length ? <>
          {msg && <span className="cmsg"><Found text={msg.value} find={find} /></span>}
          {rest.map((f, i) => <span key={i} className="kv"><span className="k">{f.key}=</span><span className={f.text ? "v s" : "v n"}>{f.text ? <>&quot;<Found text={f.value} find={find} />&quot;</> : <Found text={f.value} find={find} />}</span></span>)}
        </> : <Found text={line.text} find={find} />}
      </span>
      {open && (
        <div className="cmore" onClick={(e) => e.stopPropagation()}>
          <pre>{pretty(line) ?? line.text}</pre>
          <div className="row">
            <Button tight icon={Clipboard} onClick={() => void copy(line.text)}>Copy the line</Button>
            {line.at && <span className="small faint">{new Date(line.at * 1000).toISOString()}</span>}
            {line.container && <span className="small faint">{line.container}{line.stream && (line.stream === "err" ? ", error output" : ", standard output")}</span>}
          </div>
        </div>
      )}
    </div>
  );
});

function ContainerLog({ s, source, merged, names }: { s: Server; source: LogSource; merged: boolean; names: ContainerUse[] }) {
  const root = useStore(s.view, (v) => v.root);
  const look = useStore(looks, (v) => v);
  const [lines, set] = useState<{ id: number; line: LogLine }[]>([]);
  const [state, setState] = useState<"starting" | "live" | "ended">("starting");
  const [problem, setProblem] = useState("");
  const [hidden, hide] = useState<Set<string>>(new Set());
  const [query, setQuery] = useState("");
  const [paused, pause] = useState(false);
  const [found, setFound] = useState<{ text: string; lines: LogLine[] } | null>(null);
  const [searching, setSearching] = useState(false);
  const [turn, again] = useState(0);
  const [below, setBelow] = useState(false);
  const place = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const bottom = useRef(true);
  const waiting = useRef<{ id: number; line: LogLine }[]>([]);
  const held = useRef(false);
  held.current = paused;

  useEffect(() => {
    let stop: (() => void) | null = null;
    let over = false;
    waiting.current = [];
    set([]);
    setProblem("");
    setState("starting");
    // Lines come in bursts; the screen takes them ten times a second at most.
    const flush = setInterval(() => {
      if (held.current || !waiting.current.length) return;
      const next = waiting.current;
      waiting.current = [];
      set((l) => [...l, ...next].slice(-kept));
    }, 100);
    const failed = (e: unknown) => { if (!over) setState("ended"), setProblem((e as Error).message); };
    s.link().then((l) => l.follow(source, merged ? 200 : 500, {
      lines: (l) => { if (over) return; setState("live"); waiting.current.push(...l.map((line) => ({ id: ++serial, line }))); if (waiting.current.length > kept) waiting.current = waiting.current.slice(-kept); },
      notice: (text) => !over && setProblem(text),
      ended: (p) => { if (!over) setState("ended"), p && setProblem(p); },
    })).then((f) => (over ? f() : ((stop = f), setState((x) => (x === "starting" ? "live" : x)))), failed);
    return () => { over = true; clearInterval(flush); stop?.(); };
  }, [root, turn]);

  const all = found ? found.lines.map((line, id) => ({ id: -id - 1, line })) : lines;
  const q = query.trim().toLowerCase();
  const visible = useMemo(() => all.filter(({ line: l }) => !hidden.has(l.level) && !hidden.has("stream:" + (l.stream ?? "out")) && !(l.container && hidden.has("in:" + l.container)) && (!q || l.text.toLowerCase().includes(q))), [lines, found, hidden, q]);
  const counts = useMemo(() => {
    const c: Record<string, number> = {};
    for (const { line: l } of all) (c[l.level] = (c[l.level] ?? 0) + 1), (c["stream:" + (l.stream ?? "out")] = (c["stream:" + (l.stream ?? "out")] ?? 0) + 1);
    return c;
  }, [lines, found]);
  useLayoutEffect(() => {
    const p = place.current;
    if (p && bottom.current) p.scrollTop = p.scrollHeight;
  }, [visible, look.wrap]);
  const clear = () => { setFound(null); set([]); waiting.current = []; };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (!(isMac ? e.metaKey : e.ctrlKey) || document.querySelector("dialog:modal")) return;
      if (e.key.toLowerCase() === "f" && !e.shiftKey) e.preventDefault(), field.current?.focus(), field.current?.select();
      else if (e.key.toLowerCase() === "l" && e.shiftKey) e.preventDefault(), clear();
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, []);
  const flip = (k: string) => hide((h) => { const n = new Set(h); if (!n.delete(k)) n.add(k); return n; });
  const search = async () => {
    const text = query.trim();
    if (!text) return;
    setSearching(true);
    const l = await attempt(s.link().then((l) => l.search(source, text, 2000)));
    setSearching(false);
    if (l) bottom.current = true, setFound({ text, lines: l });
  };
  const scroll = () => {
    const p = place.current!;
    bottom.current = p.scrollHeight - p.scrollTop - p.clientHeight < 24;
    setBelow(!bottom.current);
  };
  const asText = () => visible.map(({ line: l }) => [l.at && new Date(l.at * 1000).toISOString(), merged && l.container, l.text].filter(Boolean).join(" ")).join("\n") + "\n";
  const fileName = (merged ? names.map((c) => c.name).join("+") : names[0]?.name ?? "container").replace(/[^\w.+-]+/g, "_").slice(0, 80);
  const mod = isMac ? "⌘" : "Ctrl+";
  const menu = (e: React.MouseEvent) => openMenu(menuAt(e, [
    { label: "Search the whole log", icon: FileSearch, disabled: !query.trim(), action: () => void search() },
    { label: "Find in what is shown", icon: Search, key: `${mod}F`, action: () => field.current?.focus() },
    { label: "Clear the screen", icon: Eraser, key: isMac ? "⇧⌘L" : "Ctrl+Shift+L", action: clear },
    null,
    { label: look.wrap ? "Keep each line on one row" : "Wrap long lines", icon: WrapText, action: () => looks.set({ wrap: !look.wrap }) },
    { label: look.dates ? "Show only the time" : "Show the date too", icon: CalendarClock, action: () => looks.set({ dates: !look.dates }) },
    null,
    { label: "Copy what is shown", icon: Clipboard, disabled: !visible.length, action: () => void copy(asText()).then(() => toast(`Copied ${count(visible.length, "line")}`, { kind: "ok" })) },
    { label: "Download what is shown", icon: Download, disabled: !visible.length, action: () => save(new Blob([asText()], { type: "text/plain" }), `${fileName}.log`) },
  ]));
  const chip = (k: string, name: string, extra = "") => (
    <button key={k} type="button" className={"chip ctrfilter " + extra} aria-pressed={!hidden.has(k)} onClick={() => flip(k)}>{name}<span className="num">{(counts[k] ?? 0).toLocaleString()}</span></button>
  );
  const shorts = new Map(names.map((c) => [c.name, shortName(c)]));
  return (
    <section className="log ctrlog" aria-label="Log">
      <form className="row wrap" onSubmit={(e) => { e.preventDefault(); void search(); }}>
        <SearchField ref={field} className="grow narrow" value={query} onChange={(v) => { setQuery(v); if (!v) setFound(null); }} placeholder={`Filter (${mod}F); Enter searches the whole log`} />
        <div className="row wrap ctrfilters" role="group" aria-label="Show">
          {levels.map((l) => chip(l.id, l.name, l.id))}
          {(counts["stream:err"] ?? 0) > 0 && <>{chip("stream:out", "Output")}{chip("stream:err", "Error output")}</>}
        </div>
        <IconButton label={paused ? "Go on" : "Pause"} icon={paused ? Play : Pause} aria-pressed={paused} disabled={!!found} onClick={() => pause(!paused)} />
        <IconButton label="More" icon={Ellipsis} onClick={menu} />
      </form>
      {merged && (
        <div className="row wrap ctrwho" role="group" aria-label="Containers in this log">
          {names.map((c) => <button key={c.name} type="button" className="chip ctrfilter" aria-pressed={!hidden.has("in:" + c.name)} onClick={() => flip("in:" + c.name)}><i className="ctrswatch" style={{ background: colorOf(c.name) }} />{shortName(c)}</button>)}
        </div>
      )}
      <div className="row small soft logstate" role="status">
        {found ? <><FileSearch size={14} aria-hidden /><span>{found.lines.length >= 2000 ? "The last 2,000 lines" : count(found.lines.length, "line")} with “{found.text}” in the whole log</span><button type="button" className="link" onClick={() => { setFound(null); setQuery(""); }}>Back to live</button></>
          : searching ? <><Spinner label="Searching" /><span>Searching the whole log…</span></>
          : state === "ended" ? <><span className="dot bad" /><span className="cut">{problem || "Ended"}</span><button type="button" className="link" onClick={() => again((t) => t + 1)}>Read again</button></>
          : state === "starting" ? <><span className="dot busy" />Opening</> : <><span className={"dot " + (paused ? "warn" : "ok")} />{paused ? "Paused" : "Live"}<span className="faint num">{visible.length === all.length ? count(all.length, "line") : `${visible.length.toLocaleString()} of ${count(all.length, "line")}`}</span>{problem && <span className="cut">{problem}</span>}</>}
      </div>
      <div className={"loglines clines" + (look.wrap ? " wrap" : "")} ref={place} onScroll={scroll} tabIndex={0} aria-label="Lines">
        {visible.map(({ id, line }) => <div key={id} className="logitem"><Line line={line} find={found?.text.toLowerCase() ?? q} merged={merged} dates={look.dates} short={(line.container && shorts.get(line.container)) || line.container || ""} /></div>)}
        {!visible.length && state === "live" && <p className="faint small logempty">{all.length ? "No line matches." : "Nothing was written here yet."}</p>}
      </div>
      {below && <Button className="tolast" icon={ArrowDown} onClick={() => { place.current!.scrollTop = place.current!.scrollHeight; }}>Newest</Button>}
    </section>
  );
}
