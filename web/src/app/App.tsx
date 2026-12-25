import { Activity, Braces, CircleCheck, CircleX, Command, Ellipsis, FolderOpen, HeartPulse, KeyRound, Lock, MonitorSmartphone, PanelLeft, Plus, ScrollText, Server, Settings as Gear, SquareTerminal, Waypoints, X, type LucideIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState, type CSSProperties } from "react";
import { product } from "../product";
import { Dashboard } from "../screens/Dashboard";
import { Files } from "../screens/Files";
import { Forwarding } from "../screens/Forwarding";
import { Hosts } from "../screens/Hosts";
import { Keys } from "../screens/Keys";
import { Machines } from "../screens/Machines";
import { Monitor } from "../screens/Monitor";
import { Knock } from "../screens/Sync";
import { Snippets } from "../screens/Snippets";
import { TerminalArea } from "../screens/Terminal";
import { colors, HostBadge } from "../screens/parts";
import { Button, Dialog, IconButton, Menu, menuAt, useMedia } from "../ui";
import { android } from "./android";
import { AskDialog } from "./Ask";
import { startOnAndroid } from "./back";
import { closeDialog, core, dismiss, openMenu, overlay, sync, usePreference, vault } from "./core";
import { here, lookHere } from "./here";
import { leaves } from "./layout";
import { followMessages, monitors } from "./monitors";
import { Palette } from "./Palette";
import { activeTab, askToClose, change, close, colorOf, connect, go, loadTerminals, moveTab, place, restore, sessions, showTab, tabs, type Section, type Session, type Tab } from "./sessions";
import { Store, useStore } from "./store";
import "./tunnels";
import "./usb";

/** `app` marks what works only in an app, not in a browser. */
const everything: { id: Section; name: string; icon: LucideIcon; phone?: boolean; app?: boolean }[] = [
  { id: "hosts", name: "Hosts", icon: Server, phone: true },
  { id: "dashboard", name: "Dashboard", icon: Activity, phone: true },
  { id: "monitor", name: "Monitor", icon: HeartPulse, phone: true },
  { id: "machines", name: "Machines", icon: MonitorSmartphone },
  { id: "files", name: "SFTP", icon: FolderOpen, phone: true },
  { id: "forwarding", name: "Forwarding", icon: Waypoints, app: true },
  { id: "snippets", name: "Snippets", icon: Braces },
  { id: "keys", name: "Keys", icon: KeyRound },
  { id: "logs", name: "Logs", icon: ScrollText },
  { id: "settings", name: "Settings", icon: Gear },
];
const useSections = () => {
  const inApp = useStore(here, (h) => !!h.now);
  return everything.filter((s) => inApp || !s.app);
};
export const wide = new Store({ sidebar: localStorage.getItem("sidebar") !== "rail" });
wide.subscribe(() => localStorage.setItem("sidebar", wide.value.sidebar ? "full" : "rail"));

export const Mark = ({ size = 24 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="86 86 340 340" fill="var(--accent)" aria-hidden>
    <path d="M115 185l71.5 71-71.5 71" fill="none" stroke="var(--accent)" strokeWidth="47" strokeLinecap="round" strokeLinejoin="round" />
    <path d="M233.5 256a94 94 0 1 1 188 0 94 94 0 1 1-188 0zM312.5 263.5 302 299.6a3 3 0 0 0 2.9 3.9h45.2a3 3 0 0 0 2.9-3.9l-10.5-36.1a30 30 0 1 0-30 0z" fillRule="evenodd" />
  </svg>
);

const countDown = (m: { list: { state: string }[] | null }) => m.list?.filter((x) => x.state === "down").length ?? 0;
function Sidebar({ rail }: { rail: boolean }) {
  const { view, section } = useStore(place, (p) => p);
  const { status } = useStore(vault, (v) => v);
  const stuck = useStore(sync, (s) => s.phase === "locked" || s.phase === "signed_out" || s.phase === "failed");
  const down = useStore(monitors, countDown);
  const sections = useSections();
  return (
    <nav className={"sidebar" + (rail ? " rail" : "")} aria-label="Sections">
      <div className="brand">
        <Mark />
        {!rail && <span className="grow cut">{product.name}</span>}
      </div>
      {sections.map(({ id, name, icon: Icon }) => (
        <button key={id} type="button" className={"nav" + (id === "settings" ? " last" : "")} aria-current={section === id && view === "section" ? "page" : undefined} title={rail ? name : undefined} aria-label={name} onClick={() => go(id)}>
          <Icon size={18} aria-hidden />
          {!rail && <span className="cut grow">{name}</span>}
          {id === "monitor" && down > 0 && <span className="dot bad" title={`${down} down`} />}
          {id === "settings" && stuck && <span className="dot warn" title="Syncing needs your attention" />}
        </button>
      ))}
      <div className={rail ? "col" : "row"} style={{ gap: 2 }}>
        <IconButton label={rail ? "Wider sidebar" : "Narrower sidebar"} icon={PanelLeft} onClick={() => wide.set((w) => ({ sidebar: !w.sidebar }))} />
        <IconButton label="Search everything" icon={Command} onClick={() => overlay.set({ palette: true })} />
        {status.password && <IconButton label="Lock" icon={Lock} onClick={() => void core.call("lock")} />}
      </div>
    </nav>
  );
}

function PhoneBar() {
  const { view, section } = useStore(place, (p) => p);
  const count = useStore(tabs, (t) => t.all.length);
  const down = useStore(monitors, countDown);
  const sections = useSections();
  const more = sections.filter((s) => !s.phone);
  return (
    <nav className="phonebar" aria-label="Sections">
      {sections.filter((s) => s.phone).map(({ id, name, icon: Icon }) => (
        <button key={id} type="button" aria-current={section === id && view === "section" ? "page" : undefined} onClick={() => go(id)}><Icon size={22} aria-hidden />{name}{id === "monitor" && down > 0 && <span className="dot bad" title={`${down} down`} />}</button>
      ))}
      {count > 0 && <button type="button" onClick={() => showTab(activeTab()?.id ?? tabs.value.all[0].id)}><SquareTerminal size={22} aria-hidden />Open ({count})</button>}
      <button type="button" aria-current={more.some((m) => m.id === section) && view === "section" ? "page" : undefined}
        onClick={(e) => openMenu(menuAt(e, more.map((m) => ({ label: m.name, icon: m.icon, action: () => go(m.id) }))))}><Ellipsis size={22} aria-hidden />More</button>
    </nav>
  );
}

function stateDot(list: Session[]) {
  if (list.some((s) => s.view.value.question)) return "warn";
  const states = list.map((s) => s.view.value.state.type);
  if (states.some((s) => s === "failed" || s === "ended" || s === "closed")) return "bad";
  return states.every((s) => s === "connected") ? "ok" : "busy";
}
function TabButton({ tab, current, sections: inSection }: { tab: Tab; current: boolean; sections: boolean }) {
  const s = tab.active;
  const v = useStore(s.view, (v) => v);
  const panes = leaves(tab.tree);
  const sub = v.running?.split(/\s/)[0] || (v.directory ? v.directory.split("/").pop() || "/" : "");
  const [over, setOver] = useState(false);
  usePreference("colorTabs");
  const color = colorOf(tab);
  const where = useRef({ x: 0, y: 0 });
  const menu = [
    { label: "Duplicate", action: () => connect(s.hostId, { directory: v.directory ?? undefined }) },
    { label: tab.broadcast ? "Stop typing in all panes" : "Type in all panes", disabled: panes.length < 2, action: () => change(tab.id, { broadcast: !tab.broadcast }) },
    { label: "Reconnect", action: () => panes.forEach((p) => p.reconnect()) },
    { label: "Colour", action: () => openMenu({ ...where.current, items: [{ label: "Automatic", action: () => change(tab.id, { color: undefined }) }, null, ...colors.map(([n, c]) => ({ label: n, action: () => change(tab.id, { color: c }) }))] }) },
    null,
    { label: "Close", action: () => void askToClose(panes) },
    { label: "Close others", disabled: tabs.value.all.length < 2, action: () => void askToClose(sessions().filter((x) => !panes.includes(x))) },
  ];
  return (
    <div className={"tab" + (over ? " over" : "") + (color ? " tinted" : "")} style={color ? ({ "--tab": color } as CSSProperties) : undefined} role="tab" aria-selected={current && !inSection} draggable onContextMenu={(e) => { e.preventDefault(); where.current = { x: e.clientX, y: e.clientY }; openMenu(menuAt(e, menu)); }}
      onAuxClick={(e) => e.button === 1 && void askToClose(panes)}
      onDragStart={(e) => { e.dataTransfer.setData("tab", String(tab.id)); e.dataTransfer.effectAllowed = "move"; }}
      onDragOver={(e) => { if (e.dataTransfer.types.includes("tab")) e.preventDefault(), setOver(true); }} onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); setOver(false); const id = Number(e.dataTransfer.getData("tab")); if (id && id !== tab.id) moveTab(id, tab.id); }}>
      <button type="button" onClick={() => showTab(tab.id)}>
        <span className="tabmark"><HostBadge host={s.host} color={color} over size={20} /><span className={"dot " + stateDot(panes)} /></span>
        <span className="cut">{tab.name ?? s.name}</span>
        {sub && <span className="cut faint sub">{sub}</span>}
        {panes.length > 1 && <span className="chip num">{panes.length}</span>}
        {v.bell && <span className="chip warn">!</span>}
      </button>
      <IconButton tight label={`Close ${s.name}`} icon={X} onClick={() => void askToClose(panes)} />
    </div>
  );
}
function TabStrip() {
  const { all, active } = useStore(tabs, (t) => t);
  const { view, section } = useStore(place, (p) => p);
  const phone = useMedia("(max-width: 699px)");
  const strip = useRef<HTMLDivElement>(null);
  useEffect(() => { strip.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" }); }, [active, all.length]);
  if (!all.length || (phone && view === "section")) return null;
  const home = everything.find((s) => s.id === section)!;
  return (
    <div className="tabstrip">
      <button type="button" className="home" aria-current={view === "section" ? "page" : undefined} aria-label={home.name} title={home.name} onClick={() => place.set({ view: "section" })}><home.icon size={17} aria-hidden /></button>
      <div className="tabs" role="tablist" ref={strip}>
        {all.map((t) => <TabButton key={t.id} tab={t} current={t.id === active} sections={view === "section"} />)}
      </div>
      <IconButton label="New terminal" icon={Plus} onClick={() => overlay.set({ palette: true })} />
    </div>
  );
}

const later = { logs: () => import("../screens/Logs"), settings: () => import("../screens/Settings") };
const Logs = lazy(() => later.logs().then((m) => ({ default: m.Logs })));
const Settings = lazy(() => later.settings().then((m) => ({ default: m.Settings })));
const screens: Record<Section, React.ComponentType> = { hosts: Hosts, dashboard: Dashboard, monitor: Monitor, machines: Machines, files: Files, forwarding: Forwarding, snippets: Snippets, keys: Keys, logs: Logs, settings: Settings };

export function Shell() {
  const phone = useMedia("(max-width: 699px)");
  const narrow = useMedia("(max-width: 1099px)");
  const full = useStore(wide, (w) => w.sidebar);
  const { view, section } = useStore(place, (p) => p);
  useEffect(() => { const t = setTimeout(() => { for (const load of [loadTerminals, later.logs, later.settings]) load().catch(() => {}); }, 300); return () => clearTimeout(t); }, []);
  useEffect(() => (void lookHere().then(restore), android && startOnAndroid(android), followMessages()), []);
  useEffect(() => {
    document.title = view === "session" ? `${activeTab()?.active.name ?? ""} · ${product.name}` : `${everything.find((s) => s.id === section)!.name} · ${product.name}`;
  });
  const Screen = screens[section];
  return (
    <div className={"shell" + (phone ? " phone" : "")}>
      {!phone && <Sidebar rail={narrow || !full} />}
      <main>
        <TabStrip />
        {/* Kept while a terminal shows, so nothing typed there is lost. */}
        <div className="screen" hidden={view !== "section"}><Suspense><Screen key={section} /></Suspense></div>
        {view === "session" && <TerminalArea phone={phone} />}
      </main>
      {phone && view === "section" && <PhoneBar />}
    </div>
  );
}

export function Overlays() {
  const { toasts, confirm: c, menu, dialog, palette } = useStore(overlay, (o) => o);
  const ready = useStore(vault, (v) => v.ready);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Shown again each time, to be above a dialog that opened meanwhile.
    const t = ref.current;
    if (t?.matches(":popover-open")) t.hidePopover();
    if (toasts.length) t?.showPopover();
  }, [toasts]);
  return (
    <>
      {palette && <Palette />}
      {dialog}
      <AskDialog />
      {ready && <Knock />}
      {c && (
        <Dialog title={c.title} onClose={() => c.done(false)} foot={<>
          <Button onClick={() => c.done(false)}>Cancel</Button>
          <Button kind={c.danger ? "primary danger" : "primary"} onClick={() => c.done(true)}>{c.action}</Button>
        </>}><p className="soft">{c.text}</p></Dialog>
      )}
      {menu && <Menu at={menu} onClose={() => overlay.set({ menu: null })} />}
      <div ref={ref} popover="manual" className="toasts" role="status">
        {toasts.map((t) => (
          <div key={t.id} className={"toast " + (t.kind ?? "")}>
            {t.kind === "bad" ? <CircleX size={18} aria-hidden /> : t.kind === "ok" ? <CircleCheck size={18} aria-hidden /> : null}
            <span>{t.text}</span>
            {t.action && <Button tight kind="quiet" onClick={() => { t.action!.run(); dismiss(t.id); }}>{t.action.label}</Button>}
            <IconButton tight label="Dismiss" icon={X} onClick={() => dismiss(t.id)} />
          </div>
        ))}
      </div>
    </>
  );
}
vault.subscribe(() => {
  if (vault.value.status.state === "new" || vault.value.status.state === "broken") sessions().forEach(close);
  if (!vault.value.ready && (overlay.value.dialog || overlay.value.menu || overlay.value.palette)) closeDialog(), overlay.set({ menu: null, palette: false });
});


// The tests read what is on a terminal, which is a picture to them otherwise.
if (import.meta.env.MODE === "test") Object.assign(window, { testing: { core, sessions } });
