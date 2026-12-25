import { Activity, Boxes, ChevronRight, Cloud, CopyPlus, Ellipsis, FileDown, Folder, FolderOpen, HeartPulse, FolderPlus, LayoutGrid, LayoutTemplate, List, Pencil, Play, Plus, RefreshCw, Server, SquareTerminal, Star, Trash2, X } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { ago, attempt, confirm, copy, core, count, find, library, openDialog, openMenu, setPreference, sync, title, useItems, usePreference } from "../app/core";
import { grid, map, readLayout } from "../app/layout";
import { here } from "../app/here";
import { connect, connectTo, openLayout, parseAddress, sessions, tabs } from "../app/sessions";
import { showDashboard } from "../app/servers";
import { monitorServer } from "./Monitor";
import { useStore } from "../app/store";
import type { Entry, Group, Host, Workspace } from "../core/types";
import { Button, Empty, IconButton, menuAt, SearchField, Segments, type MenuItem } from "../ui";
import { showFiles } from "./Files";
import { editGroup, editHost, editing, Editor } from "./HostEditor";
import { CloudsDialog } from "./Clouds";
import { ImportDialog } from "./Import";
import { SyncSetup } from "./Sync";
import { address, Badge, HostBadge, matching } from "./parts";
import { runCommand } from "./Snippets";

function pathTo(id: string | null): Entry<Group>[] {
  const path: Entry<Group>[] = [];
  for (let g = find("group", id); g && path.length < 20; g = find("group", g.value.parent_id)) path.unshift(g);
  return path;
}
function inside(id: string): Entry<Host>[] {
  const groups = new Set([id]);
  // Groups can be stored in any order.
  for (let n = -1; n !== groups.size; ) {
    n = groups.size;
    for (const g of library.value.group) if (g.value.parent_id && groups.has(g.value.parent_id)) groups.add(g.id);
  }
  return library.value.host.filter((h) => h.value.group_id && groups.has(h.value.group_id));
}
const openAll = (list: Entry<Host>[], name?: string) => openLayout(grid(list.map((h) => ({ host: h.id, directory: null }))), name);
function openWorkspace(w: Workspace) {
  const panes = w.panes.filter((p) => (p.host_id ? find("host", p.host_id) : here.value.now?.shell));
  if (!panes.length) return;
  const tree = panes.length === w.panes.length ? readLayout(w.layout, panes.length) : grid(panes.map((_, i) => i));
  openLayout(map(tree, (i) => ({ host: panes[i].host_id, directory: panes[i].working_directory })), w.label, { broadcast: w.broadcast, zoomed: w.focus_mode });
}
async function duplicate(h: Entry<Host>) {
  const whole = await attempt(core.get("host", h.id));
  if (whole) editHost(null, { ...whole.value, label: `${title(whole.value)} copy` });
}
async function removeAll(list: Entry<Host>[]) {
  const what = list.length === 1 ? `“${title(list[0].value)}”` : `${list.length} hosts`;
  if (await confirm({ title: `Delete ${what}?`, text: "This cannot be undone.", action: "Delete", danger: true })) for (const h of list) await attempt(core.remove(h.id, h.vault));
}
function hostMenu(h: Entry<Host>): MenuItem[] {
  return [
    { label: "Connect", icon: SquareTerminal, action: () => connect(h.id) },
    { label: "Files", icon: FolderOpen, action: () => void showFiles(h.id) },
    { label: "Dashboard", icon: Activity, action: () => showDashboard(h.id) },
    { label: "Monitor", icon: HeartPulse, action: () => void monitorServer(h.id) },
    { label: "Run a command", icon: Play, action: () => runCommand([h.id]) },
    null,
    { label: "Edit", icon: Pencil, action: () => editHost(h.id) },
    { label: "Duplicate", icon: CopyPlus, action: () => void duplicate(h) },
    { label: h.value.favorite ? "Remove from favourites" : "Add to favourites", icon: Star, action: () => void attempt(core.update("host", h.id, { favorite: !h.value.favorite })) },
    { label: "Copy ssh command", action: () => void copy(`ssh ${h.value.port && h.value.port !== 22 ? `-p ${h.value.port} ` : ""}${h.value.username ? h.value.username + "@" : ""}${h.value.address}`) },
    null,
    { label: "Delete", icon: Trash2, danger: true, action: () => void removeAll([h]) },
  ];
}

function SyncButton() {
  const off = useStore(sync, (s) => s.phase === "off");
  return off ? <Button icon={RefreshCw} onClick={() => openDialog(<SyncSetup />)}>Get them from my other devices</Button> : null;
}
export function Hosts() {
  const hosts = useItems("host");
  const groups = useItems("group");
  const workspaces = useItems("workspace");
  const recent = useStore(library, (l) => l.recent);
  const editor = useStore(editing, (e) => e.now);
  useStore(tabs, (t) => t);
  const layout = usePreference("hostLayout");
  const sort = usePreference("hostSort");
  const [query, setQuery] = useState("");
  const [tag, setTag] = useState<string | null>(null);
  const [group, setGroup] = useState<string | null>(null);
  const [chosen, choose] = useState<string[]>([]);
  const field = useRef<HTMLInputElement>(null);
  const shell = useStore(here, (h) => !!h.now?.shell);
  const inApp = useStore(here, (h) => !!h.now);

  const path = pathTo(group);
  const at = path.at(-1)?.id ?? null;
  const tags = useMemo(() => [...new Set(hosts.flatMap((h) => h.value.tags))].sort(), [hosts]);
  const searching = !!query.trim() || !!tag;
  const shown = useMemo(() => {
    let list = searching ? matching(hosts, query) : hosts.filter((h) => (find("group", h.value.group_id)?.id ?? null) === at);
    if (tag) list = list.filter((h) => h.value.tags.includes(tag));
    const used = new Map(recent.map((r) => [r.host_id, r.at]));
    if (sort === "recent") list = [...list].sort((a, b) => (used.get(b.id) ?? 0) - (used.get(a.id) ?? 0));
    if (sort === "custom") list = [...list].sort((a, b) => a.value.sort_order - b.value.sort_order);
    return [...list].sort((a, b) => Number(b.value.favorite) - Number(a.value.favorite));
  }, [hosts, groups, query, tag, at, sort, recent, searching]);
  const folders = searching ? [] : groups.filter((g) => (find("group", g.value.parent_id)?.id ?? null) === at);
  const latest = !searching && !at && hosts.length > 6 ? recent.map((r) => ({ ...r, host: hosts.find((h) => h.id === r.host_id) })).filter((r) => r.host).slice(0, 4) : [];
  const direct = parseAddress(query);
  const open = new Set(sessions().filter((s) => s.connected).map((s) => s.hostId));
  const picked = hosts.filter((h) => chosen.includes(h.id));
  const toggle = (id: string) => choose((c) => (c.includes(id) ? c.filter((x) => x !== id) : [...c, id]));

  const submit = () => {
    if (direct && !shown.some((h) => h.value.address === direct.address)) void connectTo(query);
    else if (shown[0] && query) connect(shown[0].id);
    setQuery("");
  };
  const groupMenu = (g: Entry<Group>): MenuItem[] => {
    const all = inside(g.id);
    return [
      { label: `Connect to all ${all.length || ""}`, icon: SquareTerminal, disabled: !all.length || all.length > 16, action: () => openAll(all, g.value.label) },
      { label: "Run a command on all", icon: Play, disabled: !all.length, action: () => runCommand(all.map((h) => h.id)) },
      null,
      { label: "Edit", icon: Pencil, action: () => editGroup(g.id) },
      { label: "New host in this group", icon: Plus, action: () => editHost(null, { group_id: g.id }) },
    ];
  };
  const more: MenuItem[] = [
    { label: "New group", icon: FolderPlus, action: () => editGroup(null, { parent_id: at }) },
    { label: "Import hosts", icon: FileDown, action: () => openDialog(<ImportDialog />) },
    ...(inApp ? [{ label: "Cloud accounts", icon: Cloud, action: () => openDialog(<CloudsDialog />) }] : []),
    { label: "Select all", action: () => choose(shown.map((h) => h.id)), disabled: !shown.length },
    null,
    { title: "Sort by" },
    ...(["name", "recent", "custom"] as const).map((s): MenuItem => ({ label: { name: "Name", recent: "Last used", custom: "Own order" }[s] + (sort === s ? "  ✓" : ""), action: () => void setPreference("hostSort", s) })),
  ];
  const card = (h: Entry<Host>) => {
    const v = h.value;
    const on = chosen.includes(h.id);
    return (
      <li key={h.id} className="card" aria-selected={on} data-editing={editor?.id === h.id || undefined} onContextMenu={(e) => { e.preventDefault(); openMenu(menuAt(e, hostMenu(h))); }}>
        <button type="button" className="cardmain" onClick={(e) => (chosen.length || e.metaKey || e.ctrlKey ? toggle(h.id) : connect(h.id))} aria-label={chosen.length ? `Select ${title(v)}` : `Connect to ${title(v)}`} title={chosen.length ? undefined : `Connect to ${title(v)}`}>
          <span className="mark"><HostBadge host={v} color={find("group", v.group_id)?.value.color_tag} />{open.has(h.id) && <span className="dot ok" title="Connected" />}</span>
          <span className="grow">
            <span className="row" style={{ gap: 6 }}>
              <span className="cut name">{title(v)}</span>
              {v.favorite && <Star size={12} fill="var(--warn)" color="var(--warn)" aria-label="Favourite" />}
                          </span>
            <span className="cut mono sub">{address(v)}</span>
          </span>
          {layout === "list" && v.tags.slice(0, 4).map((t) => <span key={t} className="chip">{t}</span>)}
        </button>
        {chosen.length ? <input type="checkbox" className="check" tabIndex={-1} aria-hidden checked={on} onChange={() => toggle(h.id)} /> : (
          <span className="cardtools">
            <IconButton tight label={`Edit ${title(v)}`} icon={Pencil} onClick={() => editHost(h.id)} />
            <IconButton tight label={`More for ${title(v)}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, hostMenu(h)))} />
          </span>
        )}
      </li>
    );
  };

  return (
    <div className="split">
      <div className="page">
        <form className="omni" onSubmit={(e) => { e.preventDefault(); submit(); }}>
          <SearchField ref={field} value={query} onChange={setQuery} placeholder="Find a host, or type user@address" className="grow" />
          {direct && query && <Button type="submit" kind="primary" icon={SquareTerminal}>Connect</Button>}
          <Button kind={hosts.length && !(direct && query) ? "primary" : undefined} icon={Plus} onClick={() => editHost(null, { group_id: at })}>New host</Button>
          {shell && <Button icon={SquareTerminal} onClick={() => connect(null)}>Terminal<span className="extra"> here</span></Button>}
          <Segments label="Layout" value={layout} onChange={(v) => void setPreference("hostLayout", v)} options={[{ value: "grid", icon: LayoutGrid, name: "Cards" }, { value: "list", icon: List, name: "List" }]} />
          <IconButton label="More" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, more))} />
        </form>
        {tags.length > 0 && !at && <div className="row wrap filters">{tags.map((t) => <button key={t} type="button" className="chip" aria-pressed={tag === t} onClick={() => setTag(tag === t ? null : t)}>{t}</button>)}</div>}

        {chosen.length > 0 && (
          <div className="selection" role="toolbar" aria-label="Selected hosts">
            <span className="grow num">{chosen.length} selected</span>
            <Button tight icon={SquareTerminal} disabled={picked.length > 16} onClick={() => { openAll(picked); choose([]); }}>Connect</Button>
            <Button tight icon={Play} onClick={() => runCommand(chosen)}>Run a command</Button>
            <Button tight icon={Folder} onClick={(e) => openMenu(menuAt(e, [["", "No group"], ...groups.map((g) => [g.id, g.value.label])].map(([id, label]) => ({ label, action: () => { for (const h of picked) void attempt(core.update("host", h.id, { group_id: id || null }, h.vault)); choose([]); } }))))}>Move</Button>
            <Button tight kind="danger" icon={Trash2} onClick={() => void removeAll(picked).then(() => choose([]))}>Delete</Button>
            <IconButton tight label="Done" icon={X} onClick={() => choose([])} />
          </div>
        )}

        {!hosts.length && !groups.length ? (
          <Empty icon={Server} title="Add your first server" action={<><Button kind="primary" icon={Plus} onClick={() => editHost(null)}>New host</Button><Button icon={FileDown} onClick={() => openDialog(<ImportDialog />)}>Import</Button><SyncButton /></>}>
            Type user@address in the field above to connect at once. You can also bring your hosts from an SSH config file, PuTTY, a CSV file and others.
          </Empty>
        ) : (
          <>
            {path.length > 0 && !searching && (
              <nav className="crumbs" aria-label="Group">
                <button type="button" onClick={() => setGroup(null)}>All hosts</button>
                {path.map((g) => <span key={g.id} className="row" style={{ gap: 4 }}><ChevronRight size={14} aria-hidden /><button type="button" aria-current={g.id === at || undefined} onClick={() => setGroup(g.id)}>{g.value.label}</button></span>)}
              </nav>
            )}
            {latest.length > 0 && <>
              <h2 className="sectionhead">Last used</h2>
              <ul className="cards grid">{latest.map(({ host: h, at }) => (
                <li key={h!.id} className="card"><button type="button" className="cardmain" onClick={() => connect(h!.id)}><HostBadge host={h!.value} color={find("group", h!.value.group_id)?.value.color_tag} /><span className="grow"><span className="cut name">{title(h!.value)}</span><span className="cut sub">{ago(at)}</span></span></button></li>
              ))}</ul>
            </>}
            {!searching && !at && workspaces.length > 0 && <>
              <h2 className="sectionhead">Workspaces</h2>
              <ul className="cards grid">{workspaces.map((w) => (
                <li key={w.id} className="card">
                  <button type="button" className="cardmain" onClick={() => openWorkspace(w.value)}><span className="badge workspace"><LayoutTemplate size={18} aria-hidden /></span><span className="grow"><span className="cut name">{w.value.label}</span><span className="cut sub">{w.value.panes.map((p) => p.title).join(", ")}</span></span></button>
                  <span className="cardtools"><IconButton tight label={`Delete ${w.value.label}`} icon={Trash2} onClick={async () => { if (await confirm({ title: `Delete the workspace “${w.value.label}”?`, text: "Its hosts stay.", action: "Delete", danger: true })) await attempt(core.remove(w.id, w.vault)); }} /></span>
                </li>
              ))}</ul>
            </>}
            {folders.length > 0 && <>
              <h2 className="sectionhead">Groups <span className="faint num" aria-hidden>{folders.length}</span></h2>
              <ul className="cards grid">{folders.map((g) => (
                <li key={g.id} className="card" onContextMenu={(e) => { e.preventDefault(); openMenu(menuAt(e, groupMenu(g))); }}>
                  <button type="button" className="cardmain" onClick={() => setGroup(g.id)}><Badge color={g.value.color_tag ?? "#5F4FE0"}><Boxes size={18} aria-hidden /></Badge><span className="grow"><span className="cut name">{g.value.label}</span><span className="cut sub num">{count(inside(g.id).length, "host")}</span></span></button>
                  <span className="cardtools"><IconButton tight label={`More for ${g.value.label}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, groupMenu(g)))} /></span>
                </li>
              ))}</ul>
            </>}
            {(folders.length > 0 || latest.length > 0) && shown.length > 0 && <h2 className="sectionhead">{at ? "Hosts" : folders.length ? "Hosts without a group" : "All hosts"} <span className="faint num" aria-hidden>{shown.length}</span></h2>}
            <ul className={"cards " + layout}>{shown.map(card)}</ul>
            {!shown.length && (searching ? <Empty icon={Server} title="No host matches">{direct ? "Press Enter to connect to this address." : "Try another word, or type user@address to connect to a new server."}</Empty> : !folders.length && <Empty icon={Folder} title="This group is empty" action={<Button icon={Plus} onClick={() => editHost(null, { group_id: at })}>New host here</Button>} />)}
          </>
        )}
      </div>
      {editor && <Editor key={editor.id ?? editor.kind} />}
    </div>
  );
}

