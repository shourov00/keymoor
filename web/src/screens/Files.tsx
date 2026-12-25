import {
  ArrowLeft, ArrowLeftRight, ArrowUp, CircleCheck, CircleX, Columns2, Download, Ellipsis, File, FileArchive, FileCode, FileImage, FileText, Folder, FolderInput, FolderOpen, FolderPlus, FolderSymlink, HardDrive, Pause, Pencil, Play,
  Plus, RefreshCw, RotateCw, ShieldCheck, SquareTerminal, Trash2, Upload, X, type LucideIcon,
} from "lucide-react";
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { android } from "../app/android";
import { ago, askInDialog, attempt, bytes, closeDialog, confirm, copy, core, count, duration, find, openDialog, openMenu, pick, report, setPreference, title, toast, useItems, usePreference } from "../app/core";
import { connect, place } from "../app/sessions";
import { Store, useStore } from "../app/store";
import { control, tidy, transfer, transfers } from "../app/transfers";
import { CoreError, type Files as Remote } from "../core/client";
import type { FileEntry } from "../core/types";
import { Button, Dialog, Empty, IconButton, menuAt, Spinner, Switch, useMedia, type MenuItem } from "../ui";
import { address, HostBadge, NameDialog } from "./parts";

const CodeEditor = lazy(() => import("./CodeEditor"));

interface View { host: string | null; root: boolean; path: string; entries: FileEntry[] | null; chosen: string[]; busy: boolean; problem: string; back: string[]; space: { total: number; available: number } | null }
const nothing: View = { host: null, root: false, path: "", entries: null, chosen: [], busy: false, problem: "", back: [], space: null };
const join = (dir: string, name: string) => (dir.endsWith("/") ? dir : dir + "/") + name;
const parent = (p: string) => p.replace(/\/+[^/]*\/?$/, "") || "/";

class Half {
  view = new Store<View>(nothing);
  remote: Remote | null = null;
  private turn = 0;
  private reading = 0;
  private waking: Promise<Remote> | null = null;

  get name() {
    const h = find("host", this.view.value.host);
    return h ? title(h.value) : "";
  }
  async open(host: string, path?: string, root = false) {
    const turn = ++this.turn;
    this.reading++;
    void this.remote?.close();
    this.remote = null;
    this.view.set({ ...nothing, host, root, busy: true });
    try {
      const remote = await core.openFiles(host, root, askInDialog(`Files on ${this.name}`));
      if (turn !== this.turn) return void remote.close();
      this.remote = remote;
      const start = path ?? (await core.data<{ settings: { sftp_path: string | null } }>("effective", { value: find("host", host)!.value })).settings.sftp_path;
      await this.go(start ? await remote.realPath(start).catch(() => remote.home) : remote.home);
    } catch (e) {
      if (turn === this.turn) this.view.set({ busy: false, problem: (e as Error).message });
    }
  }
  /** Its connection, made again if it is gone, as after a laptop slept or a phone had the app in the background. */
  alive(): Promise<Remote> {
    return (this.waking ??= this.wake().finally(() => (this.waking = null)));
  }
  private async wake(): Promise<Remote> {
    const { remote: old, turn } = this;
    if (old && (await old.exists("/").catch(() => false))) return old;
    const { host, root } = this.view.value;
    const remote = await core.openFiles(host!, root, askInDialog(`Files on ${this.name}`));
    if (turn !== this.turn) {
      void remote.close();
      throw new CoreError("cancelled", "");
    }
    void old?.close();
    return (this.remote = remote);
  }
  close() {
    this.turn++;
    this.reading++;
    void this.remote?.close();
    this.remote = null;
    this.view.set(nothing);
  }
  async go(path: string, keep = true, again = false): Promise<void> {
    // A large folder may answer after the one that was asked for next.
    const reading = ++this.reading;
    this.view.set({ busy: true });
    try {
      const entries = await this.remote!.list(path);
      if (reading !== this.reading) return;
      const { path: old, back } = this.view.value;
      this.view.set({ path, entries, chosen: [], busy: false, problem: "", back: keep && old && old !== path ? [...back.slice(-49), old] : back });
      this.remote!.space(path).then((space) => this.view.value.path === path && this.view.set({ space }), () => {});
    } catch (e) {
      if (reading !== this.reading) return;
      const lost = ["offline", "failed"].includes((e as { kind: string }).kind) && !(await this.remote?.exists("/").catch(() => false));
      if (lost && !again && this.remote) {
        const back = await this.alive().catch(() => null);
        if (reading !== this.reading) return;
        if (back) return this.go(path, keep, true);
      }
      this.view.set({ busy: false });
      report(e);
      // The connection is gone: say so where the files were.
      if (lost) this.view.set({ entries: null, problem: (e as Error).message });
    }
  }
  back() {
    const { back } = this.view.value;
    const to = back.at(-1);
    if (to) this.view.set({ back: back.slice(0, -1) }), void this.go(to, false);
  }
  async refresh(choose?: string) {
    if (!this.remote) return;
    const { path, chosen } = this.view.value;
    const entries = await this.remote.list(path).catch(() => null);
    if (entries && path === this.view.value.path) this.view.set({ entries, chosen: (choose ? [choose] : chosen).filter((c) => entries.some((e) => e.path === c)) });
  }
  async upload(items: { path: string; file: globalThis.File }[], dir = this.view.value.path) {
    if (!this.remote || !items.length) return;
    // Each file or folder at the top is one copy.
    const tops = Map.groupBy(items, (i) => i.path.split("/")[0]);
    for (const [root, items] of tops) transfer({ name: root, where: `to ${this.name}`, places: async () => ({ from: { outside: { type: "files", root, items } }, to: { files: (await this.alive()).id, path: join(dir, root) } }), after: () => void this.refresh() });
  }
  async download(list: FileEntry[], intoFolder: boolean) {
    const from = async (e: FileEntry) => ({ files: (await this.alive()).id, path: e.path });
    if (intoFolder) {
      const handle = await (window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> }).showDirectoryPicker({ mode: "readwrite" }).catch(() => null);
      if (handle) for (const e of list) transfer({ name: e.name, where: `to “${handle.name}” on this device`, places: async () => ({ from: await from(e), to: { outside: { type: "folder", handle } } }) });
      return;
    }
    for (const e of list) {
      const folder = isFolder(e);
      transfer({ name: e.name, where: "to this device", saveAs: e.name + (folder ? ".zip" : ""), places: async () => ({ from: await from(e), to: { outside: { type: "download", folder } } }) });
    }
  }
  copyTo(other: Half, list: FileEntry[], dir = other.view.value.path) {
    if (!this.remote || !other.remote) return;
    for (const e of list) transfer({ name: e.name, where: `to ${other.name}`, places: async () => ({ from: { files: (await this.alive()).id, path: e.path }, to: { files: (await other.alive()).id, path: join(dir, e.name) } }), after: () => void other.refresh() });
  }
}
const isFolder = (e: FileEntry) => e.kind === "directory" || e.links_to_directory;
const halves = [new Half(), new Half()] as const;
const screen = new Store({ two: false });

export async function showFiles(host: string, path?: string) {
  place.set({ view: "section", section: "files" });
  const half = halves[0].view.value.host && halves[0].view.value.host !== host && screen.value.two ? halves[1] : halves[0];
  if (half.view.value.host === host && half.remote) return path ? half.go(path) : undefined;
  await half.open(host, path);
}

const kinds: [RegExp, LucideIcon][] = [
  [/\.(png|jpe?g|gif|webp|svg|avif|ico|bmp)$/i, FileImage], [/\.(zip|tar|t?gz|bz2|xz|zst|7z|rar|deb|rpm)$/i, FileArchive],
  [/\.([cm]?[jt]sx?|py|rb|go|rs|php|java|c|h|cpp|cs|sh|sql|css|html|json|ya?ml|toml|xml|vue|swift|kt)$/i, FileCode], [/\.(txt|md|log|conf|cfg|ini|env|csv)$/i, FileText],
];
function Icon({ e }: { e: FileEntry }) {
  const I = isFolder(e) ? (e.kind === "symlink" ? FolderSymlink : Folder) : (kinds.find(([r]) => r.test(e.name))?.[1] ?? File);
  return <I size={18} aria-hidden className={isFolder(e) ? "folder" : "faint"} />;
}
const modeText = (m: number) => ["r", "w", "x"].flatMap((_, i) => [...("rwx")].map((c, j) => (m & (1 << (8 - i * 3 - j)) ? c : "-"))).join("");

async function dropped(d: DataTransfer): Promise<{ path: string; file: globalThis.File }[]> {
  const roots = [...d.items].map((i) => i.webkitGetAsEntry()).filter((e) => e !== null);
  const all: { path: string; file: globalThis.File }[] = [];
  const walk = async (e: FileSystemEntry): Promise<void> => {
    if (e.isFile) return void all.push({ path: e.fullPath.slice(1), file: await new Promise((ok, no) => (e as FileSystemFileEntry).file(ok, no)) });
    const reader = (e as FileSystemDirectoryEntry).createReader();
    for (;;) {
      const some = await new Promise<FileSystemEntry[]>((ok, no) => reader.readEntries(ok, no));
      if (!some.length) return;
      for (const s of some) await walk(s);
    }
  };
  for (const r of roots) await walk(r);
  return all;
}

function HostChoice({ half }: { half: Half }) {
  const hosts = useItems("host");
  const { problem, host } = useStore(half.view, (v) => v);
  const [query, set] = useState("");
  const shown = hosts.filter((h) => `${title(h.value)} ${h.value.address}`.toLowerCase().includes(query.toLowerCase()));
  if (!hosts.length) return <Empty icon={FolderOpen} title="No hosts yet">Add a host first. Then its files appear here.</Empty>;
  return (
    <div className="choose">
      {problem && <div className="note bad"><CircleX size={16} aria-hidden /><span className="grow">{problem.charAt(0).toUpperCase() + problem.slice(1)}.</span>{host && <Button tight onClick={() => void half.open(host)}>Try again</Button>}</div>}
      <h2>Whose files?</h2>
      <input className="input" placeholder="Search hosts" aria-label="Search hosts" value={query} onChange={(e) => set(e.target.value)} />
      <ul className="list scroll">{shown.map((h) => <li key={h.id}><button type="button" className="item" onClick={() => void half.open(h.id)}><HostBadge host={h.value} size={30} /><span className="grow"><div className="cut">{title(h.value)}</div><div className="cut mono sub">{address(h.value)}</div></span></button></li>)}</ul>
    </div>
  );
}

type Sort = "name" | "size" | "modified";
function HalfView({ half, other, two }: { half: Half; other: Half; two: boolean }) {
  const v = useStore(half.view, (v) => v);
  const otherOpen = useStore(other.view, (v) => !!v.entries);
  const hidden = usePreference("showHiddenFiles");
  const [sort, setSort] = useState<{ by: Sort; up: boolean }>({ by: "name", up: true });
  const [filter, setFilter] = useState("");
  const [typing, setTyping] = useState<string | null>(null);
  const [over, setOver] = useState<string | null>(null);
  const anchor = useRef("");
  const touch = useMedia("(pointer: coarse)");
  useEffect(() => setFilter(""), [v.path]);
  const shown = useMemo(() => {
    const by: Record<Sort, (a: FileEntry, b: FileEntry) => number> = { name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }), size: (a, b) => a.size - b.size, modified: (a, b) => (a.modified ?? 0) - (b.modified ?? 0) };
    return (v.entries ?? []).filter((e) => (hidden || !e.name.startsWith(".")) && e.name.toLowerCase().includes(filter.toLowerCase()))
      .sort((a, b) => Number(isFolder(b)) - Number(isFolder(a)) || (sort.up ? 1 : -1) * by[sort.by](a, b));
  }, [v.entries, hidden, filter, sort]);
  if (!v.host || (!v.entries && !v.busy)) return <section className="half-files"><HostChoice half={half} /></section>;
  const host = find("host", v.host);
  const chosen = shown.filter((e) => v.chosen.includes(e.path));
  const choose = (list: string[]) => half.view.set({ chosen: list });
  const act = async (work: Promise<unknown>, then?: string) => { await attempt(work); await half.refresh(then); };

  const click = (e: React.MouseEvent, f: FileEntry) => {
    if (e.shiftKey && anchor.current) {
      const [a, b] = [shown.findIndex((x) => x.path === anchor.current), shown.indexOf(f)].sort((x, y) => x - y);
      return choose(shown.slice(Math.max(0, a), b + 1).map((x) => x.path));
    }
    anchor.current = f.path;
    if (e.metaKey || e.ctrlKey) return choose(v.chosen.includes(f.path) ? v.chosen.filter((c) => c !== f.path) : [...v.chosen, f.path]);
    if (touch && !v.chosen.length) return open(f);
    if (touch) return choose(v.chosen.includes(f.path) ? v.chosen.filter((c) => c !== f.path) : [...v.chosen, f.path]);
    choose([f.path]);
  };
  const open = (f: FileEntry) => (isFolder(f) ? void half.go(f.path) : openDialog(<Viewer half={half} file={f} />));
  const remove = async (list: FileEntry[]) => {
    const what = list.length === 1 ? `“${list[0].name}”` : `${list.length} items`;
    const folders = list.some((f) => f.kind === "directory");
    if (!(await confirm({ title: `Delete ${what}?`, text: `${folders ? "Everything inside folders is deleted too. " : ""}Servers have no trash: this cannot be undone.`, action: "Delete", danger: true }))) return;
    await act((async () => { for (const f of list) await half.remote!.delete(f.path); })());
  };
  const menu = (list: FileEntry[]): MenuItem[] => {
    const one = list.length === 1 ? list[0] : null;
    return [
      { label: "Open", icon: FolderOpen, disabled: !one, action: () => open(one!) },
      { label: list.some(isFolder) ? "Download as zip" : "Download", icon: Download, action: () => void half.download(list, false) },
      ...("showDirectoryPicker" in window ? [{ label: "Download into a folder", icon: FolderInput, action: () => void half.download(list, true) }] : []),
      ...(two && otherOpen ? [{ label: `Copy to ${other.name}`, icon: ArrowLeftRight, action: () => half.copyTo(other, list) }] : []),
      null,
      { label: "Rename", icon: Pencil, disabled: !one, action: () => openDialog(<NameDialog title="Rename" label="New name" action="Rename" value={one!.name} done={async (n) => { await half.remote!.rename(one!.path, join(v.path, n)); await half.refresh(join(v.path, n)); }} />) },
      { label: "Permissions", icon: ShieldCheck, disabled: !one || one.mode === null, action: () => openDialog(<Mode half={half} file={one!} />) },
      { label: "Copy path", action: () => void copy(list.map((f) => f.path).join("\n"), "Path copied") },
      { label: "Terminal here", icon: SquareTerminal, disabled: !!one && !isFolder(one), action: () => connect(v.host!, { directory: one ? one.path : v.path }) },
      null,
      { label: "Delete", icon: Trash2, danger: true, action: () => void remove(list) },
    ];
  };
  const add: MenuItem[] = [
    { label: "Upload files", icon: Upload, action: async () => half.upload((await pick({ multiple: true })).map((file) => ({ path: file.name, file }))) },
    // Android lets nobody choose a whole folder for a page.
    ...(android ? [] : [{ label: "Upload a folder", icon: FolderInput, action: async () => half.upload((await pick({ folder: true })).map((file) => ({ path: file.webkitRelativePath || file.name, file }))) }]),
    null,
    { label: "New folder", icon: FolderPlus, action: () => openDialog(<NameDialog title="New folder" label="Name" action="Create" done={async (n) => { await half.remote!.makeDir(join(v.path, n)); await half.refresh(join(v.path, n)); }} />) },
    { label: "New file", icon: FileText, action: () => openDialog(<NameDialog title="New file" label="Name" action="Create" done={async (n) => { await half.remote!.create(join(v.path, n)); await half.refresh(join(v.path, n)); }} />) },
  ];
  const general: MenuItem[] = [
    { label: "Read again", icon: RefreshCw, action: () => void half.go(v.path, false) },
    { label: hidden ? "Hide hidden files" : "Show hidden files", action: () => void setPreference("showHiddenFiles", !hidden) },
    { label: v.root ? "Stop working as root" : "Work as root (sudo)", icon: ShieldCheck, action: () => void half.open(v.host!, v.path, !v.root) },
    { label: "Terminal here", icon: SquareTerminal, action: () => connect(v.host!, { directory: v.path }) },
    null,
    { label: "Another host", action: () => half.close() },
  ];
  const drop = async (e: React.DragEvent, dir: string) => {
    e.preventDefault();
    e.stopPropagation();
    setOver(null);
    const from = e.dataTransfer.getData("files");
    if (!from) return half.upload(await dropped(e.dataTransfer), dir);
    const source = halves[Number(from)];
    const list = source.view.value.entries!.filter((f) => source.view.value.chosen.includes(f.path));
    if (source !== half) return source.copyTo(half, list, dir);
    // Within one server, dragging onto a folder moves.
    if (dir !== v.path && !list.some((f) => f.path === dir)) await act((async () => { for (const f of list) await half.remote!.rename(f.path, join(dir, f.name)); })());
  };
  const dragging = (dir: string) => ({
    onDragOver: (e: React.DragEvent) => { if (e.dataTransfer.types.includes("Files") || e.dataTransfer.types.includes("files")) { e.preventDefault(); e.stopPropagation(); setOver(dir); } },
    onDragLeave: () => setOver(null),
    onDrop: (e: React.DragEvent) => void drop(e, dir),
  });
  const parts = v.path.split("/").filter(Boolean);
  const head = (by: Sort, label: string) => (
    <button type="button" role="columnheader" aria-sort={sort.by === by ? (sort.up ? "ascending" : "descending") : undefined} className={"col-" + by} onClick={() => setSort({ by, up: sort.by === by ? !sort.up : by === "name" })}>{label}{sort.by === by ? (sort.up ? " ↑" : " ↓") : ""}</button>
  );
  const move = (by: number) => {
    const i = shown.findIndex((f) => f.path === v.chosen.at(-1));
    const f = shown[Math.min(shown.length - 1, Math.max(0, i + by))];
    if (f) choose([f.path]), document.getElementById("f" + f.path)?.scrollIntoView({ block: "nearest" });
  };
  return (
    <section className={"half-files" + (over === v.path ? " over" : "")} aria-label={`Files on ${half.name}`} {...dragging(v.path)}>
      <div className="filehead">
        <button type="button" className="row who" onClick={(e) => openMenu(menuAt(e, general))}>{host && <HostBadge host={host.value} size={26} />}<span className="cut">{half.name}</span>{v.root && <span className="chip warn">root</span>}</button>
        <span className="grow" />
        <IconButton label="Back" icon={ArrowLeft} disabled={!v.back.length} onClick={() => half.back()} />
        <IconButton label="Up" icon={ArrowUp} disabled={v.path === "/"} onClick={() => void half.go(parent(v.path))} />
        <Button icon={Plus} onClick={(e) => openMenu(menuAt(e, add))}>Add</Button>
        <IconButton label="More" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, general))} />
      </div>
      {typing === null ? (
        <nav className="crumbs mono" aria-label="Folder">
          <button type="button" onClick={() => void half.go("/")}>/</button>
          {parts.map((p, i) => <button key={i} type="button" aria-current={i === parts.length - 1 || undefined} onClick={() => void half.go("/" + parts.slice(0, i + 1).join("/"))}>{p}{i < parts.length - 1 ? " /" : ""}</button>)}
          <button type="button" className="grow" aria-label="Type a path" onClick={() => setTyping(v.path)} />
          {v.busy && <Spinner />}
        </nav>
      ) : (
        <form onSubmit={(e) => { e.preventDefault(); const p = typing; setTyping(null); void half.remote!.realPath(p).then((r) => half.go(r)).catch(report); }}><input className="input mono" aria-label="Path" value={typing} autoFocus onFocus={(e) => e.target.select()} onChange={(e) => setTyping(e.target.value)} onBlur={() => setTyping(null)} onKeyDown={(e) => e.key === "Escape" && setTyping(null)} /></form>
      )}
      <div className="filelist" role="grid" aria-label={v.path} aria-multiselectable tabIndex={0}
        onContextMenu={(e) => { if (e.target === e.currentTarget) e.preventDefault(), openMenu(menuAt(e, [...add, null, ...general])); }}
        onClick={(e) => e.target === e.currentTarget && choose([])}
        onKeyDown={(e) => {
          if (e.target !== e.currentTarget) return;
          if (e.key === "ArrowDown") move(1);
          else if (e.key === "ArrowUp") move(-1);
          else if (e.key === "Enter" && chosen.length === 1) open(chosen[0]);
          else if ((e.key === "Delete" || (e.key === "Backspace" && e.metaKey)) && chosen.length) void remove(chosen);
          else if (e.key === "Backspace") { if (v.path !== "/") void half.go(parent(v.path)); }
          else if (e.key === "a" && (e.metaKey || e.ctrlKey)) choose(shown.map((f) => f.path));
          else if (e.key === "Escape") choose([]), setFilter("");
          else if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) setFilter(filter + e.key);
          else return;
          e.preventDefault();
        }}>
        <div className="filerow headrow" role="row">{head("name", "Name")}{head("size", "Size")}{head("modified", "Changed")}<span className="col-mode">Rights</span></div>
        {shown.map((f, i) => (
          <div key={f.path} id={"f" + f.path} role="row" className={"filerow" + (over === f.path ? " over" : "")} aria-selected={v.chosen.includes(f.path)} draggable={!touch}
            onDragStart={(e) => { if (!v.chosen.includes(f.path)) choose([f.path]); e.dataTransfer.setData("files", String(halves.indexOf(half as never))); e.dataTransfer.effectAllowed = "copyMove"; }}
            {...(isFolder(f) ? dragging(f.path) : {})}
            onClick={(e) => click(e, f)} onDoubleClick={() => !touch && open(f)}
            onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); const list = v.chosen.includes(f.path) ? chosen : [f]; if (list.length === 1) choose([f.path]); openMenu(menuAt(e, menu(list))); }} data-i={i}>
            <span className="col-name" role="gridcell"><Icon e={f} /><span className="cut">{f.name}</span>{f.link_target && <span className="cut small faint">→ {f.link_target}</span>}</span>
            <span className="col-size num" role="gridcell">{isFolder(f) ? "" : bytes(f.size)}</span>
            <span className="col-modified num" role="gridcell" title={f.modified ? new Date(f.modified * 1000).toLocaleString() : ""}>{f.modified ? ago(f.modified) : ""}</span>
            <span className="col-mode mono" role="gridcell" title={f.owner ? `${f.owner}:${f.group ?? ""}` : ""}>{f.mode !== null ? modeText(f.mode) : ""}</span>
            {touch && <IconButton tight label={`More for ${f.name}`} icon={Ellipsis} onClick={(e) => { e.stopPropagation(); openMenu(menuAt(e, [...menu([f]), null, { label: "Select", action: () => choose([...v.chosen, f.path]) }])); }} />}
          </div>
        ))}
        {!v.busy && !shown.length && <p className="faint small" style={{ padding: 24, textAlign: "center" }}>{filter ? `Nothing here contains “${filter}”.` : v.entries?.length ? "Only hidden files here." : "This folder is empty. Drop files here to upload them."}</p>}
      </div>
      <footer className="filefoot small faint num">
        <span className="grow cut">{filter ? <button type="button" className="chip accent" onClick={() => setFilter("")}>{filter}<X size={12} /></button> : chosen.length ? `${chosen.length} chosen, ${bytes(chosen.reduce((n, f) => n + (isFolder(f) ? 0 : f.size), 0))}` : count(shown.length, "item")}</span>
        {chosen.length > 0 && <>
          <Button tight icon={Download} onClick={() => void half.download(chosen, false)}>Download</Button>
          {two && otherOpen && <Button tight icon={ArrowLeftRight} onClick={() => half.copyTo(other, chosen)}>Copy across</Button>}
        </>}
        {!chosen.length && v.space && <span className="row" title="Free space"><HardDrive size={13} aria-hidden />{bytes(v.space.available)} free</span>}
      </footer>
    </section>
  );
}

function Mode({ half, file }: { half: Half; file: FileEntry }) {
  const [mode, set] = useState((file.mode ?? 0) & 0o7777);
  const [all, setAll] = useState(false);
  const go = () => half.remote!.setMode(file.path, mode, all).then(() => (closeDialog(), half.refresh()), report);
  return (
    <Dialog title={`Permissions of “${file.name}”`} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary">Apply</Button></>}>
      <table className="modes">
        <thead><tr><th />{["Read", "Write", isFolder(file) ? "Enter" : "Run"].map((h) => <th key={h}>{h}</th>)}</tr></thead>
        <tbody>{["Owner", "Group", "Everyone"].map((who, i) => (
          <tr key={who}><th>{who}{i === 0 && file.owner ? <span className="faint"> {file.owner}</span> : i === 1 && file.group ? <span className="faint"> {file.group}</span> : null}</th>
            {[0, 1, 2].map((j) => { const bit = 1 << (8 - i * 3 - j); return <td key={j}><input type="checkbox" className="check" aria-label={`${who} ${["read", "write", "run"][j]}`} checked={!!(mode & bit)} onChange={() => set(mode ^ bit)} /></td>; })}</tr>
        ))}</tbody>
      </table>
      <div className="field"><label htmlFor="octal">As a number</label><input id="octal" className="input mono" style={{ width: 96 }} value={mode.toString(8).padStart(3, "0")} onChange={(e) => /^[0-7]{0,4}$/.test(e.target.value) && set(parseInt(e.target.value || "0", 8))} /></div>
      {file.kind === "directory" && <Switch label="Also for everything inside" value={all} onChange={setAll} />}
    </Dialog>
  );
}
const imageType = (n: string) => ({ png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", avif: "image/avif", svg: "image/svg+xml", ico: "image/x-icon", bmp: "image/bmp" })[n.split(".").pop()!.toLowerCase()];
function Viewer({ half, file }: { half: Half; file: FileEntry }) {
  const [content, set] = useState<{ text: string } | { image: string } | { problem: string } | null>(null);
  const text = useRef("");
  const [changed, setChanged] = useState(false);
  const [saving, setSaving] = useState(false);
  const stamp = useRef(file.modified);
  useEffect(() => {
    const type = imageType(file.name);
    const limit = type ? 30 << 20 : 5 << 20;
    if (file.size > limit) return set({ problem: `This file is ${bytes(file.size)} large. Download it to open it.` });
    let url = "";
    half.remote!.read(file.path, limit).then((data) => {
      if (type) return set({ image: (url = URL.createObjectURL(new Blob([data as Uint8Array<ArrayBuffer>], { type }))) });
      if (data.subarray(0, 8000).includes(0)) return set({ problem: "This is not a text file. Download it to open it." });
      try {
        text.current = new TextDecoder("utf-8", { fatal: true }).decode(data);
      } catch {
        return set({ problem: "This text is not in UTF-8. Editing it here would damage it. Download it instead." });
      }
      set({ text: text.current });
    }, (e) => set({ problem: e.message }));
    return () => URL.revokeObjectURL(url);
  }, []);
  const keep = async () => {
    if (saving) return;
    setSaving(true);
    try {
      const now = await half.remote!.stat(file.path).catch(() => null);
      const go = !now || now.modified === stamp.current || (await confirm({ title: "The file has changed on the server", text: "Somebody or something else changed it after you opened it. Saving replaces that change.", action: "Save mine", danger: true }));
      if (go) {
        await half.remote!.write(file.path, new TextEncoder().encode(text.current));
        stamp.current = (await half.remote!.stat(file.path)).modified;
        setChanged(false);
        toast("Saved", { kind: "ok" });
        void half.refresh();
      }
    } catch (e) {
      report(e);
    }
    setSaving(false);
  };
  const leave = async () => { if (!changed || (await confirm({ title: "Discard your changes?", text: `“${file.name}” has changes that are not saved.`, action: "Discard", danger: true }))) closeDialog(); };
  const isText = content && "text" in content;
  return (
    <Dialog title={file.name} wide onClose={leave} foot={<><span className="grow small faint mono cut">{file.path}</span><Button icon={Download} onClick={() => void half.download([file], false)}>Download</Button>{isText && <Button kind="primary" disabled={!changed || saving} onClick={keep}>Save</Button>}</>}>
      <div className="viewer">
        {!content ? <Spinner /> : "problem" in content ? <p className="soft">{content.problem}</p> : "image" in content ? <img src={content.image} alt={file.name} /> : (
          <Suspense fallback={<Spinner />}><CodeEditor name={file.name} text={content.text} onChange={(t) => { text.current = t; setChanged(t !== content.text || changed); }} onSave={keep} /></Suspense>
        )}
      </div>
    </Dialog>
  );
}

function Transfers() {
  const all = useStore(transfers, (t) => t.all);
  if (!all.length) return null;
  const active = all.filter((t) => ["waiting", "running", "paused"].includes(t.state)).length;
  return (
    <section className="transfers" aria-label="Transfers">
      <div className="row"><h2 className="grow num">{active ? `Copying ${active}` : "Copied"}</h2><IconButton tight label={active ? "Remove finished" : "Close"} icon={X} onClick={tidy} /></div>
      <ul className="list">{all.toReversed().map((t) => {
        const p = t.progress;
        const part = p?.bytes_total ? p.bytes_done / p.bytes_total : 0;
        const live = t.state === "running" || t.state === "paused";
        return (
          <li key={t.id} className="transfer">
            {t.state === "done" ? <CircleCheck size={18} color="var(--ok)" /> : t.state === "failed" || t.state === "cancelled" ? <CircleX size={18} color={t.state === "failed" ? "var(--bad)" : "var(--text-faint)"} /> : <ArrowLeftRight size={18} color="var(--accent)" />}
            <div className="grow">
              <div className="row"><span className="cut">{t.name}</span><span className="faint small cut">{t.where}</span></div>
              {live && <div className="bar"><i style={{ width: `${part * 100}%` }} /></div>}
              <div className="small faint num cut">{t.state === "waiting" ? "Waiting" : t.state === "cancelled" ? "Cancelled" : t.state === "failed" ? t.problem : t.state === "done" ? `${count(t.report!.files, "file")}, ${bytes(t.report!.bytes)}${t.report!.skipped ? `, ${t.report!.skipped} skipped` : ""}` : p ? `${bytes(p.bytes_done)} of ${bytes(p.bytes_total)}${t.state === "paused" ? ", paused" : p.speed ? `, ${bytes(p.speed)}/s, ${duration((p.bytes_total - p.bytes_done) / p.speed)} left` : ""}` : "Looking"}</div>
            </div>
            {live && <IconButton tight label={t.state === "paused" ? "Go on" : "Pause"} icon={t.state === "paused" ? Play : Pause} onClick={() => control(t.id, t.state === "paused" ? "resume" : "pause")} />}
            {(live || t.state === "waiting") && <IconButton tight label="Cancel" icon={X} onClick={() => control(t.id, "cancel")} />}
            {(t.state === "failed" || t.state === "cancelled") && <IconButton tight label="Try again" icon={RotateCw} onClick={() => control(t.id, "again")} />}
          </li>
        );
      })}</ul>
    </section>
  );
}

export function Files() {
  const two = useStore(screen, (s) => s.two);
  const phone = useMedia("(max-width: 699px)");
  const [side, setSide] = useState(0);
  return (
    <div className="files">
      {!phone && <div className="filesbar"><h1 className="grow">SFTP</h1><Button icon={Columns2} aria-pressed={two} onClick={() => { if (two) halves[1].close(); screen.set({ two: !two }); }}>Two servers</Button></div>}
      {phone && two && <div className="row panepick">{halves.map((h, i) => <button key={i} type="button" className="chip" aria-pressed={side === i} onClick={() => setSide(i)}>{h.name || "Choose"}</button>)}</div>}
      <div className="halves">
        {(!phone || side === 0 || !two) && <HalfView half={halves[0]} other={halves[1]} two={two} />}
        {two && (!phone || side === 1) && <HalfView half={halves[1]} other={halves[0]} two={two} />}
      </div>
      <Transfers />
    </div>
  );
}
