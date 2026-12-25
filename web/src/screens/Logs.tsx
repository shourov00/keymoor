import { Bookmark, BookmarkCheck, ChevronDown, ChevronUp, Copy, Download, Ellipsis, FileText, History, Play, ScrollText, SquareTerminal, Trash2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Terminal } from "../app/xterm";
import { attempt, bytes, closeDialog, confirm, copy, core, defaultTheme, find, openDialog, openMenu, save, title, toast, useItems } from "../app/core";
import { connect, palette } from "../app/sessions";
import type { Entry, SessionLog } from "../core/types";
import { Button, Dialog, Empty, IconButton, menuAt, SearchField, Segments, Select, Spinner, TextArea } from "../ui";
import { Badge, Header, HostBadge } from "./parts";

const fileName = (l: SessionLog, end: string) => `${l.title.replace(/[^\w.-]+/g, "_")}_${new Date(l.started_at * 1000).toISOString().slice(0, 16).replace(/[:T]/g, "-")}.${end}`;

const deviceOf = (l: SessionLog) => l.device_name || l.device;
const wayOf = (l: SessionLog) => [l.protocol, l.username].filter(Boolean).join(", ");
const time = (s: number) => new Date(s * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
function dayOf(seconds: number): string {
  const [d, now] = [new Date(seconds * 1000), new Date()];
  if (d.toDateString() === now.toDateString()) return "Today";
  if (d.toDateString() === new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).toDateString()) return "Yesterday";
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short", ...(d.getFullYear() !== now.getFullYear() && { year: "numeric" }) });
}
function timesOf(l: SessionLog): string {
  if (!l.ended_at) return `${time(l.started_at)} – now`;
  // Past midnight the time alone is still clear.
  return `${time(l.started_at)} – ${l.ended_at - l.started_at < 86_400 ? "" : dayOf(l.ended_at) + ", "}${time(l.ended_at)}`;
}

function Log({ log }: { log: Entry<SessionLog> }) {
  const place = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal>(null);
  const data = useRef<Uint8Array>(null);
  const [state, set] = useState<"loading" | "still" | "playing">("loading");
  const playing = useRef(0);
  const v = log.value;
  const [comment, setComment] = useState(v.comment);
  useEffect(() => {
    const t = new Terminal({ cols: v.columns || 80, rows: Math.min(v.rows || 24, 28), disableStdin: true, scrollback: 100_000, theme: palette(defaultTheme()), fontFamily: '"JetBrains Mono Variable", monospace', fontSize: 12, allowProposedApi: true });
    term.current = t;
    t.open(place.current!);
    void attempt(core.call<Uint8Array>("readLog", log.vault, log.id)).then((d) => {
      if (!d) return closeDialog();
      data.current = d;
      t.write(d);
      set("still");
    });
    return () => (cancelAnimationFrame(playing.current), t.dispose());
  }, []);
  const play = () => {
    const d = data.current!;
    term.current!.reset();
    cancelAnimationFrame(playing.current);
    set("playing");
    let at = 0;
    // Logs hold no pauses: the whole is shown in at most twenty seconds.
    const step = Math.max(24, Math.ceil(d.length / 1200));
    const next = () => {
      term.current!.write(d.subarray(at, (at += step)));
      if (at < d.length) playing.current = requestAnimationFrame(next);
      else set("still");
    };
    next();
  };
  const leave = async () => { if (comment !== v.comment) await attempt(core.update("session_log", log.id, { comment }, log.vault)); closeDialog(); };
  return (
    <Dialog title={v.title} wide onClose={leave} foot={<>
      <span className="grow small faint num">{dayOf(v.started_at)}, {timesOf(v)} · {bytes(v.byte_count)}</span>
      <Button icon={Copy} onClick={async () => { const t = await attempt(core.data<string>("log_text", { vault: log.vault, id: log.id })); if (t) await copy(t); }}>Copy text</Button>
      <Button icon={Play} disabled={state !== "still"} onClick={play}>Play again</Button>
      <Button kind="primary" onClick={leave}>Done</Button>
    </>}>
      {state === "loading" && <Spinner />}
      <div className="recording" ref={place} />
      <TextArea label="Comment" rows={2} value={comment} onChange={setComment} hint={v.bookmarked ? undefined : "Without a bookmark, the next session replaces this log."} />
    </Dialog>
  );
}
async function download(log: Entry<SessionLog>, raw: boolean) {
  if (raw) {
    const d = await attempt(core.call<Uint8Array<ArrayBuffer>>("readLog", log.vault, log.id));
    if (d) save(new Blob([d]), fileName(log.value, "log"));
  } else {
    const t = await attempt(core.data<string>("log_text", { vault: log.vault, id: log.id }));
    if (t !== undefined) save(new Blob([t], { type: "text/plain" }), fileName(log.value, "txt"));
  }
}

type Order = "date" | "device" | "host" | "saved";
const orders: [Order, string][] = [["date", "Date"], ["device", "Device"], ["host", "Host"], ["saved", "Saved"]];
function Sessions({ query }: { query: string }) {
  const all = useItems("session_log");
  const hosts = useItems("host");
  const [found, setFound] = useState<Set<string> | null>(null);
  const [{ by, up }, sort] = useState<{ by: Order; up: boolean }>({ by: "date", up: false });
  useEffect(() => {
    if (!query.trim()) return setFound(null);
    let stopped = false;
    const t = setTimeout(() => void attempt(core.data<Entry<SessionLog>[]>("search_logs", { text: query })).then((l) => !stopped && l && setFound(new Set(l.map((x) => x.id)))), 200);
    return () => (clearTimeout(t), void (stopped = true));
  }, [query, all]);
  // They come with the newest first, and sorting keeps that order among equals.
  const shown = useMemo(() => {
    const l = found ? all.filter((l) => found.has(l.id)) : [...all];
    if (by === "saved") l.sort((a, b) => Number(b.value.bookmarked) - Number(a.value.bookmarked));
    else if (by !== "date") { const key = (l: Entry<SessionLog>) => (by === "host" ? l.value.title : deviceOf(l.value)); l.sort((a, b) => key(a).localeCompare(key(b), undefined, { numeric: true })); }
    return up ? l.reverse() : l;
  }, [all, found, by, up]);
  if (!all.length) return <Empty icon={ScrollText} title="No logs yet">What happens in a terminal is saved here by itself, encrypted like the rest of your vault: the last session of every host, and all those with a bookmark.</Empty>;
  const drop = async (l: Entry<SessionLog>) => { if (await confirm({ title: `Delete this log of “${l.value.title}”?`, text: "This cannot be undone.", action: "Delete", danger: true })) await attempt(core.remove(l.id, l.vault)); };
  const mark = (l: Entry<SessionLog>) => void attempt(core.update("session_log", l.id, { bookmarked: !l.value.bookmarked }, l.vault));
  return (
    <div className="logs">
      <div className="loghead">
        {orders.map(([o, name]) => <button key={o} type="button" aria-label={`Sort by ${name.toLowerCase()}`} aria-pressed={by === o} onClick={() => sort({ by: o, up: by === o && !up })}>{name}{by === o && (up === (o === "date") ? <ChevronUp size={14} aria-hidden /> : <ChevronDown size={14} aria-hidden />)}</button>)}
      </div>
      <ul className="list rows">
        {shown.map((l) => {
          const v = l.value;
          const host = hosts.find((h) => h.id === v.host_id);
          return (
            <li key={l.id} className="item logrow" onClick={() => openDialog(<Log log={l} />)}>
              <span className="when"><div>{dayOf(v.started_at)}</div><div className="sub num">{timesOf(v)}</div></span>
              <span className="where cut">{deviceOf(v)}</span>
              <button type="button" className="what" aria-label={`Log of ${v.title}`}>
                {host ? <HostBadge host={host.value} size={30} /> : <Badge color="#5D6480" size={30}><SquareTerminal size={16} aria-hidden /></Badge>}
                <span className="grow"><div className="cut">{v.title}</div><div className="cut sub">{v.comment || wayOf(v)}</div></span>
              </button>
              <span className="tools" onClick={(e) => e.stopPropagation()}>
                <IconButton label={v.bookmarked ? "Remove bookmark" : "Bookmark"} icon={v.bookmarked ? BookmarkCheck : Bookmark} aria-pressed={v.bookmarked} onClick={() => mark(l)} />
                <IconButton label={`More for ${v.title}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
                  { label: "Open", icon: FileText, action: () => openDialog(<Log log={l} />) },
                  { label: "Save as text", icon: Download, action: () => void download(l, false) },
                  { label: "Save with colours", icon: Download, action: () => void download(l, true) },
                  null,
                  { label: "Delete", icon: Trash2, danger: true, action: () => void drop(l) },
                ]))} />
              </span>
            </li>
          );
        })}
      </ul>
      {!shown.length && <Empty icon={FileText} title="Nothing found">The search looks at names, comments and everything that was on the screen.</Empty>}
    </div>
  );
}

function Commands({ query }: { query: string }) {
  const hosts = useItems("host");
  const [host, setHost] = useState("");
  const [list, set] = useState<string[] | null>(null);
  const load = () => void attempt(core.data<string[]>("commands", { id: host || null, text: query, limit: 300 })).then((l) => l && set(l));
  useEffect(load, [query, host]);
  const clear = async () => {
    const h = find("host", host);
    if (!(await confirm({ title: "Clear the history?", text: h ? `Forgets the commands typed on ${title(h.value)}.` : "Forgets all commands typed on all hosts, and with them the suggestions.", action: "Clear", danger: true }))) return;
    await attempt(core.data("clear_commands", { id: host || null }));
    load();
  };
  return (
    <>
      <div className="row"><div style={{ width: 260 }}><Select aria-label="Host" value={host} onChange={setHost} options={[["", "All hosts"], ...hosts.map((h): [string, string] => [h.id, title(h.value)])]} /></div><span className="grow" /><Button icon={Trash2} disabled={!list?.length} onClick={clear}>Clear</Button></div>
      {list && !list.length ? <Empty icon={History} title={query ? "Nothing found" : "No commands yet"}>{query ? null : "Commands you run in a terminal are kept here on this device, encrypted. Passwords are not."}</Empty> : (
        <ul className="list rows">{list?.map((c, i) => (
          <li key={i} className="item"><code className="grow mono cut" title={c}>{c}</code>
            {host && <Button tight icon={Play} onClick={() => connect(host, { startup: c })}>Run</Button>}
            <IconButton label="Copy" icon={Copy} onClick={() => void copy(c)} />
            <Button tight onClick={() => void attempt(core.create("snippet", { label: c.slice(0, 60), script: c, folder_id: null, tags: [], target_host_ids: [], paste_only: false, sort_order: 0 }).then(() => toast("Saved as a snippet", { kind: "ok" })))}>Save as snippet</Button>
          </li>
        ))}</ul>
      )}
    </>
  );
}

export function Logs() {
  const [part, setPart] = useState<"sessions" | "commands">("sessions");
  const [query, setQuery] = useState("");
  return (
    <div className="page">
      <Header name="Logs"><SearchField value={query} onChange={setQuery} placeholder={part === "sessions" ? "Search in logs" : "Search commands"} /></Header>
      <div className="filters"><Segments label="Show" value={part} onChange={setPart} options={[{ value: "sessions", label: "Sessions" }, { value: "commands", label: "Command history" }]} /></div>
      {part === "sessions" ? <Sessions query={query} /> : <Commands query={query} />}
    </div>
  );
}
