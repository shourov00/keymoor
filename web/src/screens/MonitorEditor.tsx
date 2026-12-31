import { ChevronRight, X } from "lucide-react";
import { useState, type ReactNode } from "react";
import { confirm, report } from "../app/core";
import { configOf, monitors, saveMonitor, showMonitor, type Monitor, type MonitorConfig, type What } from "../app/monitors";
import { remote } from "../app/remote";
import { Store, useStore } from "../app/store";
import { Button, IconButton, Input, Select, Switch, TextArea, type Choice } from "../ui";

interface Editing { id: number | null; original: MonitorConfig; draft: MonitorConfig }
export const monitorEditing = new Store<{ now: Editing | null }>({ now: null });

const starts: { [K in Exclude<What["kind"], "server">]: What } = {
  web: { kind: "web", url: "", method: "GET", headers: [], body: "", expect: "", contains: "", lacks: "", follow: true, ignore_certificate: false, certificate_days: 14 },
  port: { kind: "port", host: "", port: 0 },
  ping: { kind: "ping", host: "" },
  dns: { kind: "dns", host: "", record: "A", server: "", expect: "" },
  heartbeat: { kind: "heartbeat", grace: 3600 },
};
// Numbers of monitors mean something else on another hub.
let hub = remote.value.at;
remote.subscribe(() => { if (hub !== remote.value.at) hub = remote.value.at, monitorEditing.set({ now: null }); });
export async function leaveEditor(): Promise<boolean> {
  const e = monitorEditing.value.now;
  if (e && JSON.stringify(e.original) !== JSON.stringify(e.draft) && !(await confirm({ title: "Discard your changes?", text: "What you changed here has not been saved.", action: "Discard", danger: true }))) return false;
  monitorEditing.set({ now: null });
  return true;
}
export async function editMonitor(m: Monitor | null, kind: keyof typeof starts = "web") {
  if (!(await leaveEditor())) return;
  const draft: MonitorConfig = m ? configOf(m) : { ...starts[kind], name: "", every: kind === "heartbeat" ? 86400 : 60, timeout: 10, tries: 2, remind: 0, channels: null, paused: false, quiet_until: 0 };
  monitorEditing.set({ now: { id: m?.id ?? null, original: draft, draft } });
}

const often: Choice[] = [["20", "20 seconds"], ["30", "30 seconds"], ["60", "Minute"], ["300", "5 minutes"], ["900", "15 minutes"], ["3600", "Hour"], ["21600", "6 hours"], ["86400", "Day"]];
const seldom: Choice[] = [["60", "Minute"], ["300", "5 minutes"], ["900", "15 minutes"], ["3600", "Hour"], ["21600", "6 hours"], ["43200", "12 hours"], ["86400", "Day"], ["604800", "Week"]];
/** Keeps a value that is not one of ours. */
const having = (all: Choice[], v: number, name: (v: number) => string): Choice[] => (all.some(([x]) => x === String(v)) ? all : [...all, [String(v), name(v)]]);

function Fold({ name, summary, children }: { name: string; summary?: string; children: ReactNode }) {
  return <details className="fold"><summary><ChevronRight size={16} aria-hidden /><h3 className="grow">{name}</h3><span className="small faint cut">{summary}</span></summary><div className="col" style={{ gap: 14 }}>{children}</div></details>;
}
export function MonitorEditor() {
  const now = useStore(monitorEditing, (e) => e.now)!;
  const channels = useStore(monitors, (m) => m.channels);
  const d = now.draft;
  const [busy, setBusy] = useState(false);
  const [headers, setHeaders] = useState(d.kind === "web" ? d.headers.map(([k, v]) => `${k}: ${v}`).join("\n") : "");
  const set = (c: object) => monitorEditing.set({ now: { ...now, draft: { ...d, ...c } as MonitorConfig } });
  const digits = (v: string, done: (n: number) => void) => /^\d{0,5}$/.test(v) && done(Number(v));
  const short = (n: number) => (n ? String(n) : "");
  const guess = d.kind === "web" ? d.url.replace(/^https?:\/\//, "").replace(/\/.*$/, "") : "host" in d && d.host ? d.host : "";
  const missing = d.kind === "web" ? !d.url.trim() : d.kind === "port" ? !d.host.trim() || !d.port : d.kind === "ping" || d.kind === "dns" ? !d.host.trim() : !d.name.trim();
  const save = async () => {
    setBusy(true);
    try {
      const url = d.kind === "web" ? { url: /^https?:\/\//i.test(d.url.trim()) ? d.url.trim() : `https://${d.url.trim()}` } : {};
      const { id } = await saveMonitor(now.id, { ...d, ...url, name: d.name.trim() || guess });
      monitorEditing.set({ now: null });
      showMonitor(id);
    } catch (e) {
      report(e);
    }
    setBusy(false);
  };
  const names = { web: "website", port: "port", ping: "ping", dns: "DNS name", heartbeat: "job", server: "server" };
  return (
    <aside className="inspector" aria-label={now.id ? "Edit" : "New"}>
      <div className="inspector-head"><h2 className="grow cut">{now.id ? now.original.name : `New ${names[d.kind]}`}</h2><IconButton label="Close" icon={X} onClick={() => void leaveEditor()} /></div>
      <form className="inspector-body" id="monitor-editor" onSubmit={(e) => { e.preventDefault(); if (!missing) void save(); }}>
        {d.kind === "web" && <Input label="Address" value={d.url} onChange={(url) => set({ url })} placeholder="https://shop.example.com" mono autoFocus={!now.id} inputMode="url" />}
        {d.kind === "port" && <div className="pair"><Input label="Address" value={d.host} onChange={(host) => set({ host })} placeholder="db.example.com" mono autoFocus={!now.id} /><Input label="Port" value={short(d.port)} onChange={(v) => digits(v, (port) => port < 65536 && set({ port }))} inputMode="numeric" placeholder="5432" mono /></div>}
        {d.kind === "ping" && <Input label="Address" value={d.host} onChange={(host) => set({ host })} placeholder="router.example.com" mono autoFocus={!now.id} />}
        {d.kind === "dns" && <>
          <div className="pair"><Input label="Name" value={d.host} onChange={(host) => set({ host })} placeholder="example.com" mono autoFocus={!now.id} /><Select label="Record" value={d.record} onChange={(record) => set({ record })} options={["A", "AAAA", "CNAME", "MX", "TXT", "NS", "CAA", "SRV"].map((r): Choice => [r, r])} /></div>
          <Input label="Must contain" value={d.expect} onChange={(expect) => set({ expect })} placeholder="Any answer is fine" mono />
          <Input label="Ask this name server" value={d.server} onChange={(server) => set({ server })} placeholder="The hub's own" mono />
        </>}
        <Input label="Name" value={d.name} onChange={(name) => set({ name })} placeholder={guess || (d.kind === "heartbeat" ? "Nightly backup" : "Shown instead of the address")} autoFocus={d.kind === "heartbeat" && !now.id} />
        {d.kind === "heartbeat" ? <>
          <Select label="Calls every" value={String(d.every)} onChange={(v) => set({ every: Number(v) })} options={having(seldom, d.every, (v) => `${v} seconds`)} />
          <Select label="May be late by" value={String(d.grace)} onChange={(v) => set({ grace: Number(v) })} options={having([["0", "Nothing"], ["60", "A minute"], ["300", "5 minutes"], ["1800", "Half an hour"], ["3600", "An hour"], ["21600", "6 hours"]], d.grace, (v) => `${v} seconds`)} hint="Counted from the last call, so allow for a job that runs longer on some days." />
        </> : d.kind !== "server" && <Select label="Check every" value={String(d.every)} onChange={(v) => set({ every: Number(v) })} options={having(often, d.every, (v) => `${v} seconds`)} />}
        {d.kind === "server" && <>
          <h3 className="divide">Tell me when</h3>
          {([["cpu", "The processor is above (%)"], ["memory", "Memory is above (%)"], ["disk", "A disk is above (%)"]] as const).map(([k, label]) => <Input key={k} label={label} value={short(d.limits[k])} onChange={(v) => digits(v, (n) => n <= 100 && set({ limits: { ...d.limits, [k]: n } }))} inputMode="numeric" placeholder="Never" />)}
          <Input label="Processor and memory, for (minutes)" value={short(d.limits.minutes)} onChange={(v) => digits(v, (n) => n <= 60 && set({ limits: { ...d.limits, minutes: n } }))} inputMode="numeric" placeholder="1" hint="The average over this time counts, so short bursts do not wake you." />
          <Switch label="A container stops or is unhealthy" hint="The server then also sends the names and states of its Docker or Podman containers. Only those that ran are missed." value={!!d.containers} onChange={(containers) => set({ containers })} />
        </>}
        {d.kind === "web" && <>
          <Fold name="What is right" summary={[d.expect, d.contains && `“${d.contains}”`, d.lacks && `not “${d.lacks}”`].filter(Boolean).join(", ")}>
            <Input label="Status" value={d.expect} onChange={(expect) => set({ expect })} placeholder="200-299" mono hint="Several with commas, such as 200, 301-308." />
            <Input label="The page contains" value={d.contains} onChange={(contains) => set({ contains })} />
            <Input label="The page does not contain" value={d.lacks} onChange={(lacks) => set({ lacks })} placeholder="Error" />
            <Switch label="Follow redirects" value={d.follow} onChange={(follow) => set({ follow })} />
          </Fold>
          <Fold name="Certificate" summary={d.ignore_certificate ? "not checked" : d.certificate_days ? `${d.certificate_days} days before` : ""}>
            <Input label="Tell me so many days before it ends" value={short(d.certificate_days)} onChange={(v) => digits(v, (n) => n <= 365 && set({ certificate_days: n }))} inputMode="numeric" placeholder="Never" />
            <Switch label="Accept any certificate" hint="For your own machines with a certificate nobody else vouches for." value={d.ignore_certificate} onChange={(v) => set({ ignore_certificate: v })} />
          </Fold>
          <Fold name="Request" summary={d.method === "GET" ? "" : d.method}>
            <Select label="Method" value={d.method} onChange={(method) => set({ method })} options={["GET", "HEAD", "POST", "PUT", "OPTIONS"].map((r): Choice => [r, r])} />
            <TextArea label="Headers, one per line" mono rows={3} value={headers} placeholder="Authorization: Bearer …" hint="The hub stores these as they are, unlike your vault." onChange={(v) => { setHeaders(v); set({ headers: v.split("\n").filter((l) => l.includes(":")).map((l) => [l.slice(0, l.indexOf(":")).trim(), l.slice(l.indexOf(":") + 1).trim()]) }); }} />
            {d.method !== "GET" && d.method !== "HEAD" && <TextArea label="Body" mono rows={3} value={d.body} onChange={(body) => set({ body })} />}
          </Fold>
        </>}
        <Fold name="Messages" summary={d.channels ? `${d.channels.length} chosen` : "to all"}>
          {d.kind !== "heartbeat" && d.kind !== "server" && <div className="half">
            <Input label="Down after so many failures" value={short(d.tries)} onChange={(v) => digits(v, (n) => n <= 20 && set({ tries: n }))} inputMode="numeric" placeholder="1" />
            <Input label="Wait for an answer (s)" value={short(d.timeout)} onChange={(v) => digits(v, (n) => n <= 60 && set({ timeout: n }))} inputMode="numeric" placeholder="1" />
          </div>}
          <Select label="While it lasts, tell me again" value={String(d.remind)} onChange={(v) => set({ remind: Number(v) })} options={[["0", "Never"], ["1", "Every hour"], ["4", "Every 4 hours"], ["24", "Every day"]]} />
          <Switch label="Use every way to reach me" value={!d.channels} onChange={(all) => set({ channels: all ? null : (channels ?? []).map((c) => c.id) })} />
          {d.channels && channels?.map((c) => <Switch key={c.id} label={c.name} value={d.channels!.includes(c.id)} onChange={(on) => set({ channels: on ? [...d.channels!, c.id] : d.channels!.filter((x) => x !== c.id) })} />)}
        </Fold>
        <button type="submit" hidden />
      </form>
      <div className="inspector-foot"><Button onClick={() => void leaveEditor()}>Cancel</Button><span className="grow" /><Button kind="primary" type="submit" form="monitor-editor" disabled={busy || missing}>{now.id ? "Save" : "Start watching"}</Button></div>
    </aside>
  );
}
