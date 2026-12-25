import { Asterisk, Bird, Check, ChevronDown, Cloud, Fish, Flag, Flame, Grid2x2, HatGlasses, Infinity, Laptop, Leaf, Mountain, Network, Router, Server, Snowflake, Tornado, Triangle, Turtle, type LucideIcon } from "lucide-react";
import { useMemo, useState, type CSSProperties, type ReactNode } from "react";
import { closeDialog, find, report, title, useItems } from "../app/core";
import type { Entry, Host } from "../core/types";
import { Button, Dialog, Input, SearchField } from "../ui";

const Points = ({ size }: { size: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden><path d="M12 5.5 5 17.5h14z" /><g fill="currentColor" stroke="none"><circle cx="12" cy="5.5" r="3.4" /><circle cx="5" cy="17.5" r="3.4" /><circle cx="19" cy="17.5" r="3.4" /></g></svg>
);
/** The colour of each system with a plain symbol or letters; logos belong to others. The same as in the app's `HostIcon`. */
const systems: Record<string, [mark: string | LucideIcon | typeof Points, color: string]> = {
  ubuntu: [Points, "#E95420"], debian: [Tornado, "#C70A4B"], raspbian: [Leaf, "#C51A4A"], alpine: [Mountain, "#0D6C91"], arch: [Triangle, "#1583BD"], manjaro: ["Mj", "#1E9A58"], fedora: [Infinity, "#3C6EB4"],
  centos: [Asterisk, "#8E3F97"], rhel: [HatGlasses, "#D9150B"], rocky: [Mountain, "#0E9668"], almalinux: ["Am", "#1F5FC4"], opensuse: [Turtle, "#4C9A1F"], sles: [Turtle, "#0A8A5F"], amzn: [Cloud, "#D2700A"],
  nixos: [Snowflake, "#4C74C4"], gentoo: ["Ge", "#6A5BAE"], kali: ["Ka", "#2A5BD7"], freebsd: [Flame, "#B02A27"], openbsd: [Fish, "#A67C0C"], netbsd: [Flag, "#D9580C"], macos: [Laptop, "#5E6470"], darwin: [Laptop, "#5E6470"],
  windows: [Grid2x2, "#0078D4"], linux: [Bird, "#3D4459"], cisco: [Network, "#0A7FB0"], mikrotik: [Router, "#465063"],
};
/** What most people never need, behind one button. Open at once if something of it is in use. */
export function More({ used, children }: { used: boolean; children: ReactNode }) {
  const [chosen, choose] = useState<boolean>();
  const open = chosen ?? used;
  return (
    <>
      <button type="button" className="more" aria-expanded={open} onClick={() => choose(!open)}>{open ? "Show less" : "Show more"}<ChevronDown size={16} aria-hidden /></button>
      {open && children}
    </>
  );
}
export const colors: [string, string][] = [["Red", "#EF7681"], ["Orange", "#EE9A5A"], ["Yellow", "#E3BE4F"], ["Green", "#5DC98F"], ["Cyan", "#4FC3DC"], ["Blue", "#6FB2EE"], ["Purple", "#B594EA"], ["Gray", "#94A5AD"]];
/** Light colours get darker until something white can be seen on them. */
const fill = (hex: string) => {
  const [r, g, b] = [1, 3, 5].map((i) => { const c = parseInt(hex.slice(i, i + 2), 16) / 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; });
  const light = 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  return light > 0.28 ? `color-mix(in srgb, ${hex} ${Math.round((0.28 / light) ** (1 / 2.2) * 100)}%, black)` : hex;
};
export function Badge({ color, size = 36, title: t, children }: { color: string; size?: number; title?: string; children: ReactNode }) {
  return <span className="badge" style={{ "--c": fill(color), width: size, height: size, fontSize: size * 0.4 } as CSSProperties} title={t}>{children}</span>;
}
/** `color` is for a host without one of its own, or with `over` for every host. */
export function HostBadge({ host, color, over, size = 36 }: { host: Host; color?: string | null; over?: boolean; size?: number }) {
  const [Icon, own] = systems[host.icon ?? ""] ?? [Server, null];
  return <Badge color={(over ? color : null) ?? host.color_tag ?? own ?? color ?? "#5D6480"} size={size} title={host.icon ?? undefined}>{typeof Icon === "string" ? Icon : <Icon size={size * 0.54} aria-hidden />}</Badge>;
}
export const address = (h: Host) => `${h.username ? h.username + "@" : ""}${h.address}${h.port && h.port !== 22 ? ":" + h.port : ""}`;

export function Header({ name, children }: { name: string; children?: ReactNode }) {
  return <header className="head"><h1>{name}</h1>{children}</header>;
}
export function NameDialog({ title: t, label, value = "", action, done, hint }: { title: string; label: string; value?: string; action: string; hint?: string; done: (name: string) => Promise<unknown> }) {
  const [name, set] = useState(value);
  const [error, setError] = useState("");
  const go = () => name.trim() && done(name.trim()).then(closeDialog, (e) => setError(e.message));
  return (
    <Dialog title={t} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={!name.trim()}>{action}</Button></>}>
      <Input label={label} value={name} onChange={(v) => { set(v); setError(""); }} error={error} hint={hint} autoFocus onFocus={(e) => { const dot = value.lastIndexOf("."); e.target.setSelectionRange(0, dot > 0 ? dot : value.length); }} />
    </Dialog>
  );
}
export function matching(hosts: Entry<Host>[], query: string): Entry<Host>[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return hosts.filter(({ value: h }) => {
    const text = [h.label, h.address, h.username, h.notes, ...h.tags, find("group", h.group_id)?.value.label].join(" ").toLowerCase();
    return words.every((w) => text.includes(w));
  });
}
export function HostPicker({ title: t, action, multiple, chosen = [], done }: { title: string; action?: string; multiple?: boolean; chosen?: string[]; done: (ids: string[]) => void }) {
  const [query, set] = useState("");
  const [ids, pick] = useState(chosen);
  const hosts = useItems("host");
  const shown = useMemo(() => matching(hosts, query), [hosts, query]);
  const finish = (list: string[]) => { closeDialog(); try { done(list); } catch (e) { report(e); } };
  return (
    <Dialog title={t} onClose={closeDialog} onSubmit={() => (multiple ? ids.length && finish(ids) : shown[0] && finish([shown[0].id]))}
      foot={multiple && <>
        <Button kind="quiet" onClick={() => pick(shown.every((h) => ids.includes(h.id)) ? [] : shown.map((h) => h.id))}>{shown.every((h) => ids.includes(h.id)) ? "None" : "All"}</Button>
        <span className="grow" />
        <Button onClick={closeDialog}>Cancel</Button>
        <Button type="submit" kind="primary" disabled={!ids.length}>{action} {ids.length > 0 && `(${ids.length})`}</Button>
      </>}>
      <SearchField className="" value={query} onChange={set} placeholder="Search hosts" autoFocus />
      <ul className="list" style={{ minHeight: 120, maxHeight: "50dvh", overflow: "auto", margin: "0 -8px" }}>
        {shown.map((h) => (
          <li key={h.id}>
            <button type="button" className="item" aria-pressed={multiple ? ids.includes(h.id) : undefined} onClick={() => (multiple ? pick(ids.includes(h.id) ? ids.filter((i) => i !== h.id) : [...ids, h.id]) : finish([h.id]))}>
              <HostBadge host={h.value} size={30} />
              <span className="grow"><div className="cut">{title(h.value)}</div><div className="cut mono sub">{address(h.value)}</div></span>
              {multiple && <span className={"tick" + (ids.includes(h.id) ? " on" : "")}>{ids.includes(h.id) && <Check size={14} aria-hidden />}</span>}
            </button>
          </li>
        ))}
        {!shown.length && <li className="faint small" style={{ padding: 12 }}>No hosts.</li>}
      </ul>
    </Dialog>
  );
}
