import { ArrowDown, Bot, Copy, Download, FileSearch, Globe, Pause, Play, RefreshCw, ScrollText, ShieldAlert } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ago, attempt, bytes, closeDialog, copy, count, openDialog, save } from "../app/core";
import { dash, type Server } from "../app/servers";
import { Store, useStore } from "../app/store";
import type { LogLine, LogPlace, LogSource, PageUse, WebReport } from "../core/types";
import { Button, Dialog, Empty, IconButton, Input, SearchField, Segments, Select, Spinner } from "../ui";
import { Chart, Ranking, Tile } from "../ui/charts";
import { AsRoot, percent, useLoaded } from "./Dashboard";

const keyOf = (s: LogSource) => JSON.stringify(s);
export const logName = (s: LogSource) => (s.type === "journal" ? "Everything (system journal)" : s.type === "kernel" ? "Kernel" : s.type === "file" ? s.path : s.type === "containers" ? s.names.join(", ") : s.name.replace(/\.service$/, ""));
/** The name first, because the folder is often long. */
const optionName = (p: LogPlace) => {
  const at = p.source.type === "file" ? p.source.path.lastIndexOf("/") : -1;
  const facts = [...(at >= 0 ? [(p.source as { path: string }).path.slice(0, at) || "/"] : []), ...(p.size !== null ? [bytes(p.size)] : [])];
  return (at >= 0 ? (p.source as { path: string }).path.slice(at + 1) : logName(p.source)) + (facts.length ? `  (${facts.join(", ")})` : "");
};
const kept = 5000;

function usePlaces(s: Server) {
  const { places, root } = useStore(s.view, (v) => v);
  const [error, set] = useState("");
  const load = () => (set(""), void s.findLogs().catch((e) => set((e as Error).message)));
  useEffect(() => { if (!places) load(); }, [places, root]);
  return { places, error, load };
}
/** What is chosen, kept while other tabs are shown. */
const chosenWeb = new Store<{ by: Record<string, string>; minutes: number }>({ by: {}, minutes: 1440 });

function FileDialog({ s }: { s: Server }) {
  const [path, set] = useState("");
  const go = () => { closeDialog(); dash.set({ host: s.host, tab: "logs", source: { type: "file", path: path.trim() } }); };
  return (
    <Dialog title="Read another file" onClose={closeDialog} onSubmit={() => path.trim() && go()} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={!path.trim()}>Read</Button></>}>
      <Input label="Path on the server" mono value={path} onChange={set} placeholder="/var/www/app/storage/logs/laravel.log" autoFocus />
    </Dialog>
  );
}

export function LogView({ s }: { s: Server }) {
  const { places, error, load } = usePlaces(s);
  const picked = useStore(dash, (d) => d.source);
  const list = places?.places ?? [];
  const source = picked ?? (list.find((p) => p.readable) ?? list[0])?.source ?? null;
  if (!source) return error ? <Empty icon={ScrollText} title="The logs could not be listed" action={<Button icon={RefreshCw} onClick={load}>Try again</Button>}>{error}</Empty> : places ? <Empty icon={ScrollText} title="No logs found" action={<Button onClick={() => openDialog(<FileDialog s={s} />)}>Read a file</Button>} /> : <div className="empty"><Spinner /><p>Looking for logs…</p></div>;
  const known = list.some((p) => keyOf(p.source) === keyOf(source));
  const group = (name: string, of: LogPlace[]) => (of.length ? [{ group: name, options: of.map((p) => [keyOf(p.source), optionName(p)] as [string, string]) }] : []);
  const options = [
    ...(known ? [] : group("Chosen", [{ source, size: null, modified: null, readable: true, web: false }])),
    ...group("System", list.filter((p) => p.source.type === "journal" || p.source.type === "kernel")),
    ...group("Services", list.filter((p) => p.source.type === "service")),
    ...group("Containers", list.filter((p) => p.source.type === "container")),
    ...group("Files", list.filter((p) => p.source.type === "file" && p.readable)),
    ...group("Files only an administrator can read", list.filter((p) => p.source.type === "file" && !p.readable)),
  ];
  return (
    <>
      {places?.incomplete && <AsRoot s={s}>This user cannot read every log on this server.</AsRoot>}
      <Log key={keyOf(source)} s={s} source={source} pick={
        <div className="row logpick"><Select aria-label="Log" value={keyOf(source)} onChange={(v) => dash.set({ source: JSON.parse(v) })} options={options} />
          <IconButton label="Read another file" icon={FileSearch} onClick={() => openDialog(<FileDialog s={s} />)} /></div>
      } />
    </>
  );
}

const times = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
const days = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const pretty = (text: string) => {
  const at = text.search(/[{[]/);
  if (at < 0) return null;
  try { return text.slice(0, at) + JSON.stringify(JSON.parse(text.slice(at)), null, 2); } catch { return null; }
};
const Line = memo(function Line({ line, find }: { line: LogLine; find: string }) {
  const [open, set] = useState(false);
  const shown = open ? (pretty(line.text) ?? line.text) : line.text;
  const at = find ? shown.toLowerCase().indexOf(find) : -1;
  const toggle = () => { if (getSelection()?.isCollapsed ?? true) set(!open); };
  return (
    <div className={"logline " + line.level + (open ? " open" : "")} onClick={toggle} title={line.at && !open ? new Date(line.at * 1000).toLocaleString() : undefined}>
      <span className="logtime">{line.at ? times.format(line.at * 1000) : ""}</span>
      <span className="loglevel" title={line.level === "error" ? "Error" : line.level === "warning" ? "Warning" : undefined}>{line.level === "error" ? "E" : line.level === "warning" ? "W" : ""}</span>
      <span className="logtext">{line.program && <span className="logprogram">{line.program} </span>}{at < 0 ? shown : <>{shown.slice(0, at)}<mark>{shown.slice(at, at + find.length)}</mark>{shown.slice(at + find.length)}</>}</span>
      {open && <IconButton tight label="Copy this line" icon={Copy} onClick={(e) => { e.stopPropagation(); void copy(line.text); }} />}
    </div>
  );
});

let serial = 0;
function Log({ s, source, pick }: { s: Server; source: LogSource; pick: ReactNode }) {
  const root = useStore(s.view, (v) => v.root);
  const [lines, set] = useState<{ id: number; line: LogLine }[]>([]);
  const [state, setState] = useState<"starting" | "live" | "ended">("starting");
  const [problem, setProblem] = useState("");
  const [level, setLevel] = useState<"all" | "warning" | "error">("all");
  const [query, setQuery] = useState("");
  const [paused, pause] = useState(false);
  const [found, setFound] = useState<{ text: string; lines: LogLine[] } | null>(null);
  const [searching, setSearching] = useState(false);
  const [turn, again] = useState(0);
  const [below, setBelow] = useState(false);
  const place = useRef<HTMLDivElement>(null);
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
    s.link().then((l) => l.follow(source, 500, {
      lines: (l) => { if (over) return; setState("live"); waiting.current.push(...l.map((line) => ({ id: ++serial, line }))); if (waiting.current.length > kept) waiting.current = waiting.current.slice(-kept); },
      notice: (text) => !over && setProblem(text),
      ended: (p) => { if (!over) setState("ended"), p && setProblem(p); },
    })).then((f) => (over ? f() : ((stop = f), setState((x) => (x === "starting" ? "live" : x)))), failed);
    return () => { over = true; clearInterval(flush); stop?.(); };
  }, [root, turn]);

  const all = found ? found.lines.map((line, id) => ({ id: -id - 1, line })) : lines;
  const q = query.trim().toLowerCase();
  const shown = useMemo(() => all.filter(({ line: l }) => (level === "all" || l.level === "error" || (level === "warning" && l.level === "warning")) && (!q || l.text.toLowerCase().includes(q) || l.program?.toLowerCase().includes(q))), [lines, found, level, q]);
  useLayoutEffect(() => {
    const p = place.current;
    if (p && bottom.current) p.scrollTop = p.scrollHeight;
  }, [shown]);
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
  let day = "";
  return (
    <section className="log" aria-label={`Log ${logName(source)}`}>
      <form className="row wrap" onSubmit={(e) => { e.preventDefault(); void search(); }}>
        {pick}
        <SearchField className="grow narrow" value={query} onChange={(v) => { setQuery(v); if (!v) setFound(null); }} placeholder="Filter, or press Enter to search the whole log" />
        <Segments label="Level" value={level} onChange={setLevel} options={[{ value: "all", label: "All" }, { value: "warning", label: "Warnings" }, { value: "error", label: "Errors" }]} />
        <IconButton label={paused ? "Go on" : "Pause"} icon={paused ? Play : Pause} aria-pressed={paused} disabled={!!found} onClick={() => pause(!paused)} />
        <IconButton label="Save what is shown" icon={Download} disabled={!shown.length} onClick={() => save(new Blob([shown.map(({ line: l }) => [l.at && new Date(l.at * 1000).toISOString(), l.program, l.text].filter(Boolean).join(" ")).join("\n") + "\n"], { type: "text/plain" }), `${logName(source).replace(/[^\w.-]+/g, "_").replace(/^_/, "")}.txt`)} />
      </form>
      <div className="row small soft logstate" role="status">
        {found ? <><FileSearch size={14} aria-hidden /><span>{found.lines.length >= 2000 ? "The last 2,000 lines" : count(found.lines.length, "line")} with “{found.text}” in the whole log</span><button type="button" className="link" onClick={() => { setFound(null); setQuery(""); }}>Back to live</button></>
          : searching ? <><Spinner label="Searching" /><span>Searching the whole log…</span></>
          : state === "ended" ? <><span className="dot bad" /><span className="cut">{problem || "Ended"}</span><button type="button" className="link" onClick={() => again((t) => t + 1)}>Read again</button></>
          : state === "starting" ? <><span className="dot busy" />Opening</> : <><span className={"dot " + (paused ? "warn" : "ok")} />{paused ? "Paused" : "Live"}<span className="faint num">{shown.length === all.length ? count(all.length, "line") : `${shown.length.toLocaleString()} of ${count(all.length, "line")}`}</span>{problem && <span className="cut">{problem}</span>}</>}
      </div>
      <div className="loglines" ref={place} onScroll={scroll} tabIndex={0} aria-label="Lines">
        {shown.map(({ id, line }) => {
          const d = line.at ? days.format(line.at * 1000) : day;
          const fresh = d !== day;
          day = d;
          return <div key={id} className="logitem">{fresh && <div className="logday">{d}</div>}<Line line={line} find={found?.text.toLowerCase() ?? q} /></div>;
        })}
        {!shown.length && state === "live" && <p className="faint small logempty">{all.length ? "No line matches." : "Nothing was written here yet."}</p>}
      </div>
      {below && <Button className="tolast" icon={ArrowDown} onClick={() => { place.current!.scrollTop = place.current!.scrollHeight; }}>Newest</Button>}
    </section>
  );
}

const seconds = (v: number | null) => (v === null ? "–" : v < 1 ? `${Math.round(v * 1000)} ms` : `${v.toFixed(v < 10 ? 1 : 0)} s`);
const amount = (v: number) => (v >= 10000 ? new Intl.NumberFormat(undefined, { notation: "compact" }).format(v) : v.toLocaleString());

export function WebTraffic({ s }: { s: Server }) {
  const { places, error, load } = usePlaces(s);
  const { by, minutes } = useStore(chosenWeb, (v) => v);
  const list = places?.places.filter((p) => p.web) ?? [];
  const source = (by[s.host] && (JSON.parse(by[s.host]) as LogSource)) || (list.find((p) => p.readable) ?? list[0])?.source;
  if (!places) return error ? <Empty icon={Globe} title="The logs could not be listed" action={<Button icon={RefreshCw} onClick={load}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Looking for web server logs…</p></div>;
  const all = places.places.filter((p) => p.source.type !== "kernel" && p.source.type !== "journal");
  const option = (p: LogPlace): [string, string] => [keyOf(p.source), optionName(p)];
  const change = (v: string) => chosenWeb.set((c) => ({ by: { ...c.by, [s.host]: v } }));
  const others = all.filter((p) => !p.web);
  return (
    <>
      <div className="row wrap">
        <div className="logpick"><Select aria-label="Log of the web server" value={source ? keyOf(source) : ""} onChange={change}
          options={[...(source ? [] : [["", "Choose a log"] as [string, string]]), ...(list.length ? [{ group: "Web servers", options: list.map(option) }] : []), ...(others.length ? [{ group: "Other logs", options: others.map(option) }] : [])]} /></div>
        <span className="grow" />
        <Segments label="Time" value={String(minutes)} onChange={(m) => chosenWeb.set({ minutes: Number(m) })} options={[{ value: "60", label: "1 hour" }, { value: "1440", label: "24 hours" }, { value: "10080", label: "7 days" }, { value: "0", label: "All" }]} />
      </div>
      {places.incomplete && <AsRoot s={s}>This user cannot read every log on this server.</AsRoot>}
      {source ? <Traffic key={keyOf(source)} s={s} source={source} minutes={minutes || null} /> : (
        <Empty icon={Globe} title="No web server log found">Logs of nginx, Apache, Caddy and Traefik are found by themselves. If yours is somewhere else, or in a container, choose it above.</Empty>
      )}
    </>
  );
}
const code = (n: string) => <span className={"dot " + (n[0] === "5" ? "bad" : n[0] === "4" ? "warn" : "ok")} />;

function Pages({ title, note, rows, columns, empty }: { title: string; note?: ReactNode; rows: PageUse[]; columns: [string, (p: PageUse) => string][]; empty: string }) {
  const [all, show] = useState(false);
  return (
    <section className="chart">
      <header><h3>{title}</h3>{note && <span className="chartnote">{note}</span>}</header>
      {!rows.length ? <p className="faint small">{empty}</p> : (
        <table className="table"><thead><tr><th>Page</th>{columns.map(([n]) => <th key={n} className="right">{n}</th>)}</tr></thead>
          <tbody>{(all ? rows : rows.slice(0, 10)).map((p) => <tr key={p.path}><td title={p.path}><span className="cut mono">{p.path}</span></td>{columns.map(([n, f]) => <td key={n} className="right num nowrap">{f(p)}</td>)}</tr>)}</tbody></table>
      )}
      {rows.length > 10 && <button type="button" className="link small" onClick={() => show(!all)}>{all ? "Show less" : `Show ${rows.length - 10} more`}</button>}
    </section>
  );
}
function Traffic({ s, source, minutes }: { s: Server; source: LogSource; minutes: number | null }) {
  const root = useStore(s.view, (v) => v.root);
  const { data: r, error, needsRoot, busy, reload } = useLoaded(async () => (await s.link()).web(source, minutes), [root, minutes]);
  if (!r) {
    if (needsRoot) return <AsRoot s={s}>Only an administrator can read this log.</AsRoot>;
    return error ? <Empty icon={Globe} title="This log could not be read" action={<Button icon={RefreshCw} onClick={reload}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Reading the log…</p></div>;
  }
  return <div className={"col traffic" + (busy ? " waiting" : "")} style={{ gap: "var(--space-4)" }}>{error && <div className="note bad"><span>{error}</span></div>}<Report r={r} reload={reload} busy={busy} /></div>;
}
function Report({ r, reload, busy }: { r: WebReport; reload: () => void; busy: boolean }) {
  if (!r.requests)
    return <Empty icon={Globe} title={r.strange ? "These lines are not requests" : "No requests in this time"} action={<Button icon={RefreshCw} onClick={reload}>Read again</Button>}>{r.strange ? "The log is not in a form that is understood: the usual form of nginx and Apache, or JSON of Caddy, nginx and Traefik." : "Choose a longer time or another log."}</Empty>;
  const share = (n: number) => (n / r.requests) * 100;
  const buckets = r.buckets;
  const at = buckets.map((b) => b.at);
  const open = (path: string) => void copy(path, "Address copied");
  return (
    <>
      {r.cut_off && <div className="note warn"><ShieldAlert size={18} aria-hidden /><span>This log is very large. Only its newest part was read, from {new Date(r.from * 1000).toLocaleString()} on.</span></div>}
      <div className="tiles">
        <Tile name="Requests" value={amount(r.requests)} detail={r.robots ? <><Bot size={13} aria-hidden /> {percent(share(r.robots))} by robots</> : undefined} />
        <Tile name="Visitors" value={amount(r.visitors)} detail="different addresses" />
        <Tile name="Server errors" value={amount(r.server_errors)} detail={`${percent(share(r.server_errors))} of all`} state={share(r.server_errors) >= 5 ? "bad" : share(r.server_errors) >= 1 ? "warn" : undefined} />
        <Tile name="Sent" value={bytes(r.bytes)} detail={`${bytes(Math.round(r.bytes / r.requests))} each`} />
        <Tile name="Answered in" value={r.timed ? seconds(r.typical) : "–"} detail={r.timed ? `95 of 100 within ${seconds(r.slow)}` : "not in this log"} />
      </div>
      <Chart title="Requests" form="bars" whole times={at} step={r.step} format={amount} height={190} note={<button type="button" className="row link" onClick={reload} disabled={busy}><RefreshCw size={13} aria-hidden />Read again</button>}
        series={[{ name: "Answered", color: "var(--chart-1)", values: buckets.map((b) => b.fine) }, { name: "Refused or missing (4xx)", color: "var(--chart-3)", values: buckets.map((b) => b.client_errors) }, { name: "Server errors (5xx)", color: "var(--chart-2)", values: buckets.map((b) => b.server_errors) }]} more={(i) => [["sent", bytes(buckets[i].bytes)]]} />
      {r.timed && <Chart title="Slow answers" note="95 of 100 requests were faster than this" form="line" times={at.map((t) => t + r.step / 2)} format={seconds} series={[{ name: "95 of 100 within", color: "var(--chart-1)", values: buckets.map((b) => b.slow) }]} />}
      <div className="charts">
        <Pages title="Most requested" rows={r.pages} empty="Nothing" columns={[["Requests", (p) => amount(p.count)], ["Errors", (p) => (p.errors ? amount(p.errors) : "")], ["Sent", (p) => bytes(p.bytes)]]} />
        {r.timed ? <Pages title="Slowest" rows={r.slowest} empty="Nothing" columns={[["Usually", (p) => seconds(p.typical)], ["95 of 100", (p) => seconds(p.slow)], ["Requests", (p) => amount(p.count)]]} /> : (
          <section className="chart"><header><h3>Slowest</h3></header><p className="soft small">This log does not say how long answers took. With nginx, add <code className="mono">$request_time</code> to the end of your <code className="mono">log_format</code>; with Apache, add <code className="mono">%D</code> to <code className="mono">LogFormat</code>. New requests then show up here.</p></section>
        )}
        <Pages title="With server errors" rows={r.broken} empty="No page failed. Good." columns={[["Errors", (p) => amount(p.errors)], ["Requests", (p) => amount(p.count)]]} />
        <Ranking title="Asked for but missing" rows={r.missing} empty="Nothing was missing." onPick={open} />
        <Ranking title="Addresses" rows={r.addresses} onPick={open} />
        <Ranking title="Answers" rows={r.statuses.map((x) => ({ ...x, mark: code(x.name), detail: answers[x.name] }))} />
        <Ranking title="Programs" rows={r.browsers} />
        <Ranking title="Came from" rows={r.referrers} empty="No other site sent visitors." />
        {r.hosts.length > 1 && <Ranking title="Sites" rows={r.hosts} />}
      </div>
    </>
  );
}
const answers: Record<string, string> = { "200": "fine", "201": "created", "204": "fine, empty", "206": "a part", "301": "moved", "302": "elsewhere", "304": "unchanged", "307": "elsewhere", "308": "moved", "400": "not understood", "401": "login needed", "403": "forbidden", "404": "missing", "405": "not allowed", "408": "took too long", "413": "too large", "429": "too many requests", "499": "visitor left", "500": "error in the site", "502": "site is down", "503": "overloaded or away", "504": "site is too slow" };

export function Logins({ s }: { s: Server }) {
  const root = useStore(s.view, (v) => v.root);
  const [minutes, set] = useState("1440");
  const { data: r, error, needsRoot, busy, reload } = useLoaded(async () => (await s.link()).logins(Number(minutes)), [s, root, minutes], { of: s, name: `logins ${minutes}` });
  const head = (
    <div className="row"><h2 className="sectionhead grow">Logins over SSH</h2>
      <IconButton label="Read again" icon={RefreshCw} className={busy ? "busy" : ""} onClick={reload} />
      <Segments label="Time" value={minutes} onChange={set} options={[{ value: "1440", label: "24 hours" }, { value: "10080", label: "7 days" }, { value: "43200", label: "30 days" }]} /></div>
  );
  if (!r) return <>{head}{needsRoot ? <AsRoot s={s}>Only an administrator can read who logged in.</AsRoot> : error ? <Empty icon={ShieldAlert} title="The logins could not be read" action={<Button icon={RefreshCw} onClick={reload}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Reading logins…</p></div>}</>;
  const most = r.addresses[0];
  return (
    <>
      {head}
      {error && <div className="note bad"><span>{error}</span></div>}
      <div className="tiles">
        <Tile name="Failed" value={amount(r.failed)} detail={r.failed ? `from ${count(r.address_count, "address", "addresses")}` : "nobody tried"} />
        <Tile name="Logged in" value={amount(r.accepted)} detail={r.logins[0] ? `last ${ago(r.logins[0].at)}` : "nobody"} />
        <Tile name="Most persistent" value={most ? <span className="mono tileaddress">{most.name}</span> : "–"} detail={most ? count(most.count, "attempt") : undefined} />
      </div>
      <Chart title="Attempts" form="bars" whole times={r.buckets.map((b) => b.at)} step={r.step} format={amount} series={[{ name: "Logged in", color: "var(--chart-1)", values: r.buckets.map((b) => b.accepted) }, { name: "Failed", color: "var(--chart-2)", values: r.buckets.map((b) => b.failed) }]} />
      <div className="charts">
        <section className="chart">
          <header><h3>Who logged in</h3></header>
          {!r.logins.length ? <p className="faint small">Nobody in this time.</p> : (
            <div className="tallest"><table className="table short"><thead><tr><th>Name</th><th>From</th><th className="opt">With</th><th className="right">When</th></tr></thead>
              <tbody>{r.logins.map((l, i) => <tr key={i}><td><span className="cut">{l.user}</span></td><td className="mono">{l.address}</td><td className="opt">{l.method === "publickey" ? "a key" : l.method === "password" ? "a password" : l.method}</td><td className="right nowrap" title={new Date(l.at * 1000).toLocaleString()}>{ago(l.at)}</td></tr>)}</tbody></table></div>
          )}
        </section>
        <Ranking title="Failed attempts by address" rows={r.addresses} empty="None" onPick={(a) => void copy(a, "Address copied")} />
        <Ranking title="Names they tried" rows={r.users} empty="None" />
        {r.failed > 200 && <section className="chart"><header><h3>What to do about it</h3></header><p className="soft small">Attempts like these reach every server on the internet. They get nowhere if passwords are switched off for SSH and only keys are allowed (<code className="mono">PasswordAuthentication no</code>). A program such as fail2ban keeps the most persistent ones out.</p><Button tight onClick={() => dash.set({ tab: "security" })}>See how this server is locked</Button></section>}
      </div>
    </>
  );
}
