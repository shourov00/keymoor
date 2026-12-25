import { Activity,
  ArrowDown, ArrowDownToLine, ArrowUp, Braces, CircleDot, ClipboardPaste, Columns2, Copy, Ellipsis, Eraser, FolderOpen, History, KeyRound, LoaderCircle, Maximize2, Minimize2, Palette as Brush, Pencil, Radio, RefreshCw,
  Rows2, Save, Search, Sparkles, TriangleAlert, Upload, X, type LucideIcon,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { Ask } from "../app/Ask";
import { assistant } from "../app/assistant";
import { attempt, core, copy, count, library, openDialog, openMenu, pick, toast, useItems, usePreference } from "../app/core";
import { boxes, leaves, map, setRatio, writeLayout } from "../app/layout";
import { activeTab, askToClose, change, close, colorOf, go, place, shortcuts, shortcutText, split, tabs, type Session, type Tab } from "../app/sessions";
import { showDashboard } from "../app/servers";
import { useStore } from "../app/store";
import { Button, IconButton, menuAt, SearchField, Segments, Spinner, useMedia, type MenuItem } from "../ui";
import { AssistantBar } from "./Assistant";
import { showFiles } from "./Files";
import { editHost } from "./HostEditor";
import { NameDialog } from "./parts";
import { runSnippet } from "./Snippets";

const keyOf = (name: string) => { const s = shortcuts.find((s) => s.name === name); return s && shortcutText(s); };

function sessionMenu(s: Session, tab: Tab): MenuItem[] {
  const v = s.view.value;
  const themes = [...library.value.theme.map((t) => t.value.name), ...library.value.themes.map((t) => t.name)];
  const host = s.hostId;
  const ofServer: MenuItem[] = host ? [
    { label: "Files of this server", icon: FolderOpen, action: () => void showFiles(host, v.directory ?? undefined) },
    { label: "Dashboard of this server", icon: Activity, action: () => showDashboard(host) },
    { label: "Upload a file and paste its path", icon: Upload, disabled: !s.connected, action: async () => s.upload(await pick({ multiple: true })) },
    { label: "Type the saved password", icon: KeyRound, disabled: !s.connected, action: () => s.typePassword() },
  ] : [];
  return [
    { label: "Copy", icon: Copy, disabled: !s.term.hasSelection(), action: () => void copy(s.term.getSelection()) },
    { label: "Paste", icon: ClipboardPaste, action: () => void s.pasteFromClipboard() },
    { label: "Find", icon: Search, key: keyOf("Find in terminal"), action: () => s.view.set({ searching: true }) },
    null,
    { label: "Split right", icon: Columns2, key: keyOf("Split right"), action: () => split("row") },
    { label: "Split down", icon: Rows2, key: keyOf("Split down"), action: () => split("column") },
    { label: tab.broadcast ? "Stop typing in all panes" : "Type in all panes", icon: Radio, disabled: leaves(tab.tree).length < 2, action: () => change(tab.id, { broadcast: !tab.broadcast }) },
    { label: "Save this layout as a workspace", icon: Save, action: () => saveWorkspace(tab) },
    null,
    ...(assistant.value.name ? [{ label: "Describe a command", icon: Sparkles, action: () => assistant.set({ open: "command" }) }, { label: "Explain this output", icon: Sparkles, action: () => assistant.set({ open: "output" }) }] : []),
    ...ofServer,
    { label: v.recording ? "Stop logging" : "Log this session", icon: CircleDot, disabled: !s.connected, action: () => void s.record() },
    { label: "Clear", icon: Eraser, action: () => s.term.clear() },
    { label: "Theme", icon: Brush, action: () => openMenu({ x: innerWidth - 260, y: 90, items: [{ label: "Default", action: () => { s.theme = undefined; s.style(); } }, null, ...themes.map((n) => ({ label: n, action: () => { s.theme = library.value.theme.find((t) => t.value.name === n)?.id ?? n; s.style(); } }))] }) },
    null,
    { label: "Reconnect", icon: RefreshCw, action: () => s.reconnect() },
    ...(host ? [{ label: "Edit host", icon: Pencil, action: () => (go("hosts"), editHost(host)) }] : []),
    { label: "Close", icon: X, key: keyOf("Close pane"), action: () => void askToClose([s]) },
  ];
}
function saveWorkspace(tab: Tab) {
  openDialog(<NameDialog title="Save workspace" label="Name" action="Save" value={tab.name ?? ""} done={async (label) => {
    const list = leaves(tab.tree);
    await core.create("workspace", {
      label, layout: writeLayout(map(tab.tree, (s) => list.indexOf(s))), broadcast: tab.broadcast, focus_mode: tab.zoomed,
      panes: list.map((s) => ({ host_id: s.hostId, title: s.name, working_directory: s.view.value.directory, command: null })),
    });
    change(tab.id, { name: label });
    toast("Workspace saved. It is on the Hosts page.", { kind: "ok" });
  }} />);
}

/** Something is on the screen that should stay readable. */
const written = ({ term: { rows, buffer: { active: b } } }: Session) => b.length > rows || b.cursorY > 0 || b.cursorX > 0;

function Connecting({ s }: { s: Session }) {
  const v = useStore(s.view, (v) => v);
  const st = v.state;
  if (v.question) return <div className="cover"><Ask key={JSON.stringify(v.question.question)} question={v.question.question} done={(a) => { v.question!.done(a); s.focus(); }} /></div>;
  if (st.type === "connecting" && !written(s))
    return (
      <div className="cover" aria-live="polite">
        <div className="ask">
          <div className="row"><Spinner label="Connecting" /><h2 className="cut">Connecting to {s.name}</h2></div>
          <ol className="steps">{v.steps.slice(-5).map((x, i) => <li key={i} className="small soft">{x.text}</li>)}</ol>
          <Button onClick={() => close(s)}>Cancel</Button>
        </div>
      </div>
    );
  if (st.type === "failed")
    return (
      <div className="cover">
        <div className="ask">
          <div className="row"><TriangleAlert className="bad" size={20} /><h2>{s.hostId ? `Could not connect to ${s.name}` : "Could not open a terminal"}</h2></div>
          <p className="soft" style={{ overflowWrap: "anywhere" }}>{st.reason.charAt(0).toUpperCase() + st.reason.slice(1)}.</p>
          {v.steps.length > 0 && <ol className="steps">{v.steps.slice(-4).map((x, i) => <li key={i} className="small faint">{x.text}</li>)}</ol>}
          <div className="row wrap" style={{ justifyContent: "flex-end" }}>
            <Button onClick={() => close(s)}>Close</Button>
            {s.hostId && <Button onClick={() => { go("hosts"); editHost(s.hostId); }}>Edit host</Button>}
            <Button kind="primary" icon={RefreshCw} onClick={() => s.reconnect()} autoFocus>Try again</Button>
          </div>
        </div>
      </div>
    );
  return null;
}
function StateLine({ s }: { s: Session }) {
  const v = useStore(s.view, (v) => v);
  const [now, tick] = useState(0);
  const st = v.state;
  useEffect(() => {
    tick(0);
    if (st.type !== "waiting") return;
    const t = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, [st]);
  const text =
    st.type === "waiting" ? `Connection lost: ${st.reason}. Next try in ${Math.max(0, st.seconds - now)} s.`
    : st.type === "unreachable" ? "The server does not answer at the moment."
    : st.type === "ended" ? (st.signal ? `Ended by ${st.signal}.` : `Ended${st.code ? ` with code ${st.code}` : ""}.`)
    : st.type === "closed" ? "Closed."
    : st.type === "connecting" && written(s) && !v.question ? "Connecting again" : null;
  if (!text) return null;
  return (
    <div className="stateline" role="status">
      {st.type === "connecting" ? <LoaderCircle size={16} className="turn" /> : <span className={"dot " + (st.type === "waiting" || st.type === "unreachable" ? "warn" : "bad")} />}
      <span className="grow">{text}</span>
      {st.type !== "connecting" && st.type !== "unreachable" && <Button tight onClick={() => { s.reconnect(); s.focus(); }}>{st.type === "waiting" ? "Try now" : "Connect again"}</Button>}
      {st.type === "ended" && <Button tight onClick={() => close(s)}>Close</Button>}
    </div>
  );
}
function Suggestions({ s }: { s: Session }) {
  const { suggestions: list, chosen } = useStore(s.view, (v) => v);
  if (!list.length) return null;
  const t = s.term;
  const cell = { w: t.element!.querySelector(".xterm-screen")!.clientWidth / t.cols, h: t.element!.querySelector(".xterm-screen")!.clientHeight / t.rows };
  const { cursorX: x, cursorY: y } = t.buffer.active;
  const above = y > t.rows - 10 && y > 8;
  const style: CSSProperties = { left: Math.min(x * cell.w, Math.max(0, t.cols * cell.w - 340)), ...(above ? { bottom: (t.rows - y) * cell.h + 8 } : { top: (y + 1) * cell.h + 10 }) };
  const icon: Record<string, LucideIcon> = { history: History, snippet: Braces, folder: FolderOpen };
  return (
    <div className="suggest" style={style} role="listbox" aria-label="Suggestions">
      {list.map((x, i) => {
        const Icon = icon[x.kind];
        return (
          <button key={i} type="button" role="option" aria-selected={i === chosen} tabIndex={-1} onMouseDown={(e) => e.preventDefault()} onClick={() => s.accept(i)}>
            {Icon ? <Icon size={14} aria-hidden /> : <span className="faint mono" style={{ width: 14 }}>›</span>}
            <span className="mono cut">{x.title}</span>
            <span className="faint small cut grow">{x.detail}</span>
          </button>
        );
      })}
    </div>
  );
}
function Find({ s }: { s: Session }) {
  const [text, set] = useState("");
  const [regex, setRegex] = useState(false);
  const [count, setCount] = useState<{ resultIndex: number; resultCount: number } | null>(null);
  const colors = { matchOverviewRuler: "#E9B44C", activeMatchColorOverviewRuler: "#A69BFF", matchBackground: "#5c4a1e", activeMatchBackground: "#4a3fb0" };
  useEffect(() => {
    const d = s.search.onDidChangeResults(setCount);
    return () => (d.dispose(), s.search.clearDecorations());
  }, [s]);
  const look = (t: string, back = false) => s.search[back ? "findPrevious" : "findNext"](t, { regex, decorations: colors, incremental: !back && t !== text });
  const end = () => { s.view.set({ searching: false }); s.focus(); };
  return (
    <div className="find">
      <SearchField autoFocus value={text} placeholder="Find" onChange={(t) => { set(t); if (t) look(t); else s.search.clearDecorations(), setCount(null); }}
        onKeyDown={(e) => { if (e.key === "Enter") e.preventDefault(), look(text, !e.shiftKey); if (e.key === "Escape") end(); }} />
      <span className="small faint num" style={{ minWidth: 52 }}>{text && count ? (count.resultCount ? `${count.resultIndex + 1} of ${count.resultCount}` : "None") : ""}</span>
      <Button tight kind="quiet" aria-pressed={regex} aria-label="Regular expression" title="Regular expression" className="mono" onClick={() => setRegex(!regex)}>.*</Button>
      <IconButton tight label="Earlier" icon={ArrowUp} onClick={() => look(text, true)} />
      <IconButton tight label="Later" icon={ArrowDown} onClick={() => look(text)} />
      <IconButton tight label="Close" icon={X} onClick={end} />
    </div>
  );
}

function Pane({ s, tab, style, single }: { s: Session; tab: Tab; style: CSSProperties; single: boolean }) {
  const place = useRef<HTMLDivElement>(null);
  const v = useStore(s.view, (v) => v);
  const [over, setOver] = useState(false);
  useLayoutEffect(() => {
    const p = place.current!;
    s.show(p);
    let due = 0;
    const o = new ResizeObserver(() => { cancelAnimationFrame(due); due = requestAnimationFrame(() => s.resize()); });
    o.observe(p);
    return () => (o.disconnect(), cancelAnimationFrame(due), s.hide());
  }, [s]);
  const active = tab.active === s;
  usePreference("colorTabs");
  const color = single ? colorOf(tab) : s.color;
  const actions = (
    <>
      {tab.broadcast && <span className="chip warn"><Radio size={12} aria-hidden />All panes</span>}
      <IconButton tight label="Split right" icon={Columns2} onClick={() => { change(tab.id, { active: s }); split("row"); }} />
      {!single && <IconButton tight label={tab.zoomed ? "Show all panes" : "Only this pane"} icon={tab.zoomed ? Minimize2 : Maximize2} onClick={() => change(tab.id, { active: s, zoomed: !tab.zoomed })} />}
      <IconButton tight label="More" icon={Ellipsis} onClick={(e) => { change(tab.id, { active: s }); openMenu(menuAt(e, sessionMenu(s, tab))); }} />
      {!single && <IconButton tight label="Close pane" icon={X} onClick={() => void askToClose([s])} />}
    </>
  );
  return (
    <section className={"pane" + (active && !single ? " active" : "")} style={style} aria-label={s.name} onFocusCapture={() => !active && change(tab.id, { active: s })}
      onDragOver={(e) => { if (s.hostId && e.dataTransfer.types.includes("Files")) e.preventDefault(), setOver(true); }} onDragLeave={() => setOver(false)}
      onDrop={(e) => { if (!e.dataTransfer.files.length || !s.hostId) return; e.preventDefault(); setOver(false); void s.upload([...e.dataTransfer.files]); }}>
      <header className={"panehead" + (color ? " tinted" : "")} style={color ? ({ "--tab": color } as CSSProperties) : undefined}>
        <span className="cut">{s.name}</span>
        <span className="cut faint small grow mono">{v.running || v.title || v.directory || `${s.host.username ? s.host.username + "@" : ""}${s.host.address}`}</span>
        {v.progress !== null && <span className="chip accent num">{Math.round(v.progress)}%</span>}
        {actions}
      </header>
      <div className="paneplace" ref={place} onContextMenu={(e) => {
        // Programs that use the mouse get the click themselves.
        if (s.term.modes.mouseTrackingMode !== "none" && !e.shiftKey) return;
        e.preventDefault();
        openMenu(menuAt(e, sessionMenu(s, tab)));
      }} />
      {v.passwordPrompt && s.connected && <Button className="floating" icon={KeyRound} onClick={() => s.typePassword()}>Type the saved password</Button>}
      {v.back && <IconButton className="floating down" label="To the newest output" icon={ArrowDownToLine} onClick={() => { s.term.scrollToBottom(); s.focus(); }} />}
      {v.searching && <Find s={s} />}
      {active && <AssistantBar s={s} />}
      <Suggestions s={s} />
      <StateLine s={s} />
      <Connecting s={s} />
      {over && <div className="dropzone">Drop to upload and paste the path</div>}
    </section>
  );
}
function Bar({ tab, way, axis, box, at, area }: { tab: Tab; at: number; area: React.RefObject<HTMLDivElement | null> } & ReturnType<typeof boxes>["bars"][number]) {
  const row = axis === "row";
  const pos = row ? { left: `${(box.x + box.w * at) * 100}%`, top: `${box.y * 100}%`, height: `${box.h * 100}%` } : { top: `${(box.y + box.h * at) * 100}%`, left: `${box.x * 100}%`, width: `${box.w * 100}%` };
  const set = (r: number) => change(tab.id, { tree: setRatio(activeTab()!.tree, way, r) });
  return (
    <div className={"divider " + axis} style={pos} role="separator" aria-orientation={row ? "vertical" : "horizontal"} aria-label="Resize panes" aria-valuenow={Math.round(at * 100)} tabIndex={0}
      onDoubleClick={() => set(0.5)}
      onKeyDown={(e) => { const d = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key]; if (d) e.preventDefault(), set(at + d * 0.02); }}
      onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
      onPointerMove={(e) => {
        if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
        const r = area.current!.getBoundingClientRect();
        set(row ? ((e.clientX - r.left) / r.width - box.x) / box.w : ((e.clientY - r.top) / r.height - box.y) / box.h);
      }} />
  );
}

function SidePanel({ s, kind }: { s: Session; kind: "snippets" | "history" }) {
  const [query, set] = useState("");
  const snippets = useItems("snippet");
  const [commands, setCommands] = useState<string[]>([]);
  const [here, setHere] = useState(true);
  const [imported, setImported] = useState(0);
  const keeps = usePreference("keepHistory");
  const addHistory = async () => {
    const n = await attempt(s.importHistory());
    if (n !== undefined) toast(n ? `${count(n, "command")} added` : "Nothing new was found", { kind: "ok" });
    setImported(imported + 1);
  };
  useEffect(() => {
    if (kind === "history") void attempt(core.data<string[]>("commands", { id: here ? s.hostId : null, text: query, limit: 100 })).then((c) => c && setCommands(c));
  }, [kind, query, s, here, imported]);
  const words = query.toLowerCase();
  const shown = snippets.filter((x) => `${x.value.label} ${x.value.script} ${x.value.tags.join(" ")}`.toLowerCase().includes(words));
  return (
    <aside className="sidepanel" aria-label={kind === "snippets" ? "Snippets" : "History"}>
      <div className="row">
        <Segments label="Panel" value={kind} onChange={(panel) => place.set({ panel })} options={[{ value: "snippets", label: "Snippets" }, { value: "history", label: "History" }]} />
        <span className="grow" />
        <IconButton label="Close" icon={X} onClick={() => { place.set({ panel: null }); s.focus(); }} />
      </div>
      <SearchField className="" value={query} onChange={set} placeholder={kind === "snippets" ? "Search snippets" : "Search commands"} />
      {kind === "history" && s.hostId && <Segments label="Where" value={here ? "here" : "all"} onChange={(v) => setHere(v === "here")} options={[{ value: "here", label: "This host" }, { value: "all", label: "All hosts" }]} />}
      <ul className="list scroll">
        {kind === "snippets"
          ? shown.map((x) => (
              <li key={x.id} className="item">
                <button type="button" className="grow" onClick={() => runSnippet(x, "paste")} title="Put it at the prompt">
                  <div className="cut">{x.value.label}</div>
                  <div className="cut mono faint small">{x.value.script.split("\n")[0]}</div>
                </button>
                <Button tight onClick={() => runSnippet(x, "run")}>Run</Button>
              </li>
            ))
          : commands.map((c, i) => (
              <li key={i} className="item">
                <button type="button" className="grow mono cut small" title={c} onClick={() => s.insert(c, false)}>{c}</button>
                <Button tight onClick={() => s.insert(c, true)}>Run</Button>
              </li>
            ))}
        {(kind === "snippets" ? shown : commands).length === 0 && <li className="faint small" style={{ padding: 12 }}>{query ? "Nothing found." : kind === "snippets" ? "Snippets are commands you use again and again. Add some on the Snippets page." : "Commands you run appear here."}</li>}
      </ul>
      {kind === "history" && s.hostId && s.connected && keeps && <Button title="Reads what the shell on the server remembers. Nothing is changed there." onClick={() => void addHistory()}>Add the server’s history</Button>}
    </aside>
  );
}

const bar: { label: string; send?: string; app?: string; latch?: "control" | "alt"; act?: "paste" | "snippets"; name?: string }[] = [
  { label: "esc", send: "\x1b" }, { label: "tab", send: "\t" }, { label: "ctrl", latch: "control" }, { label: "alt", latch: "alt" },
  { label: "←", send: "\x1b[D", app: "\x1bOD", name: "Left" }, { label: "↓", send: "\x1b[B", app: "\x1bOB", name: "Down" }, { label: "↑", send: "\x1b[A", app: "\x1bOA", name: "Up" }, { label: "→", send: "\x1b[C", app: "\x1bOC", name: "Right" },
  { label: "^C", send: "\x03", name: "Control C" }, { label: "/", send: "/" }, { label: "-", send: "-" }, { label: "|", send: "|" }, { label: "~", send: "~" }, { label: "Paste", act: "paste" }, { label: "Snippets", act: "snippets" },
  { label: "home", send: "\x1b[H" }, { label: "end", send: "\x1b[F" }, { label: "pgup", send: "\x1b[5~" }, { label: "pgdn", send: "\x1b[6~" }, { label: "^D", send: "\x04", name: "Control D" }, { label: "^Z", send: "\x1a", name: "Control Z" },
];
function KeyBar({ s }: { s: Session }) {
  const v = useStore(s.view, (v) => v);
  const repeat = useRef<ReturnType<typeof setInterval>>(undefined);
  const stop = () => clearInterval(repeat.current);
  useEffect(() => stop, []);
  const act = (k: (typeof bar)[number]) => {
    if (k.latch) return s.view.set((v) => ({ [k.latch!]: !v[k.latch!] }));
    if (k.act === "paste") return void s.pasteFromClipboard();
    if (k.act) return place.set({ panel: "snippets" });
    s.press(k.app && s.term.modes.applicationCursorKeysMode ? k.app : k.send!);
  };
  return (
    // Keys do not take the focus, or the on-screen keyboard would close.
    <div className="keybar" role="toolbar" aria-label="Terminal keys" onPointerDown={(e) => e.preventDefault()} onMouseDown={(e) => e.preventDefault()}>
      {bar.map((k) => (
        <button key={k.label} type="button" aria-label={k.name} aria-pressed={k.latch ? v[k.latch] : undefined}
          onPointerDown={() => { if (k.app) { stop(); repeat.current = setTimeout(() => (repeat.current = setInterval(() => act(k), 60)), 400) as never; } }} onPointerUp={stop} onPointerCancel={stop} onPointerLeave={stop}
          onClick={() => act(k)}>{k.label}</button>
      ))}
    </div>
  );
}

export function TerminalArea({ phone }: { phone: boolean }) {
  const tab = useStore(tabs, (t) => t.all.find((x) => x.id === t.active));
  const panel = useStore(place, (p) => p.panel);
  const touch = useMedia("(pointer: coarse)");
  const area = useRef<HTMLDivElement>(null);
  if (!tab) return null;
  const { panes, bars } = boxes(tab.tree);
  const alone = phone || tab.zoomed || panes.length === 1;
  const full: CSSProperties = { inset: 0 };
  return (
    <div className="session">
      <div className="area" ref={area}>
        {panes.filter((p) => !alone || p.leaf === tab.active).map(({ leaf, box }) => (
          <Pane key={leaf.id} s={leaf} tab={tab} single={panes.length === 1} style={alone ? full : { left: `${box.x * 100}%`, top: `${box.y * 100}%`, width: `${box.w * 100}%`, height: `${box.h * 100}%` }} />
        ))}
        {!alone && bars.map((b) => <Bar key={b.way} {...{ tab, area }} {...b} />)}
      </div>
      {panel && <SidePanel s={tab.active} kind={panel} />}
      {phone && panes.length > 1 && (
        <div className="row panepick" role="tablist" aria-label="Panes">
          {panes.map(({ leaf }) => <button key={leaf.id} type="button" role="tab" className="chip" aria-pressed={leaf === tab.active} onClick={() => change(tab.id, { active: leaf })}>{leaf.name}</button>)}
        </div>
      )}
      {touch && <KeyBar s={tab.active} />}
    </div>
  );
}

