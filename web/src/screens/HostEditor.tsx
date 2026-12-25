import { ArrowDown, ArrowUp, ChevronRight, Plus, Star, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { attempt, confirm, core, count, find, library, openDialog, report, title, toast, useItems } from "../app/core";
import { here, lookHere } from "../app/here";
import { connect } from "../app/sessions";
import { Store, useStore } from "../app/store";
import type { Group, Host, SerialSettings, Settings } from "../core/types";
import { Button, IconButton, Input, Select, TextArea, type Choice } from "../ui";
import { colors, HostPicker, More } from "./parts";
import { newKey } from "./Keys";

type Draft = Partial<Host & Group>;
/** What the form shows at once; everything else waits behind a button. */
const plain = new Set(["label", "address", "group_id", "parent_id", "port", "username", "password", "key_id", "identity_id", "favorite", "icon", "sort_order"]);
const usesMore = (d: Draft) => Object.entries(d).some(([k, v]) => !plain.has(k) && v != null && v !== "" && v !== false && !(Array.isArray(v) && !v.length));
interface Editing { kind: "host" | "group"; id: string | null; original: Draft; draft: Draft }
export const editing = new Store<{ now: Editing | null }>({ now: null });

const dirty = (e: Editing) => JSON.stringify(e.original) !== JSON.stringify(e.draft);
export async function leaveEditor(): Promise<boolean> {
  const e = editing.value.now;
  if (e && dirty(e) && !(await confirm({ title: "Discard your changes?", text: "What you changed here has not been saved.", action: "Discard", danger: true }))) return false;
  editing.set({ now: null });
  return true;
}
async function edit(kind: "host" | "group", id: string | null, start: Draft) {
  if (editing.value.now?.id === id && id) return;
  if (!(await leaveEditor())) return;
  const value = id ? ((await attempt(core.get(kind, id)))?.value as Draft | undefined) : start;
  if (value) editing.set({ now: { kind, id, original: value, draft: value } });
}
export const editHost = (id: string | null, start: Draft = {}) => void edit("host", id, start);
export const editGroup = (id: string | null, start: Draft = {}) => void edit("group", id, start);

const onOff: Choice[] = [["true", "On"], ["false", "Off"]];

function Section({ name, children, open, summary }: { name: string; children: ReactNode; open?: boolean; summary?: string }) {
  return (
    <details className="fold" open={open}>
      <summary><ChevronRight size={16} aria-hidden /><h3 className="grow">{name}</h3><span className="small faint cut">{summary}</span></summary>
      <div className="col" style={{ gap: 14 }}>{children}</div>
    </details>
  );
}

const wired: SerialSettings = { baud_rate: 9600, data_bits: 8, stop_bits: 1, parity: "none", flow_control: "none" };
function Serial({ d, set }: { d: Draft; set: (c: Draft) => void }) {
  const ports = useStore(here, (h) => h.now?.serial) ?? [];
  useEffect(() => void lookHere(), []);
  const s = d.serial ?? wired;
  const all = [...new Set([...ports, ...(d.serial_device ? [d.serial_device] : [])])].sort();
  const number = (label: string, k: "baud_rate" | "data_bits" | "stop_bits", from: number[]) => (
    <Select label={label} value={String(s[k])} onChange={(v) => set({ serial: { ...s, [k]: Number(v) } })} options={from.map((n): Choice => [String(n), String(n)])} />
  );
  return (
    <>
      <Select label="Port" hint={all.length ? undefined : "Connect the cable or adapter first."} value={d.serial_device ?? ""} onChange={(v) => set({ serial_device: v || null, serial: s })} options={[["", all.length ? "Choose" : "No serial port found"], ...all.map((p): Choice => [p, p])]} />
      <div className="half">{number("Speed", "baud_rate", [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600])}{number("Data bits", "data_bits", [5, 6, 7, 8])}</div>
      <div className="half">{number("Stop bits", "stop_bits", [1, 2])}<Select label="Parity" value={s.parity} onChange={(v) => set({ serial: { ...s, parity: v as SerialSettings["parity"] } })} options={[["none", "None"], ["even", "Even"], ["odd", "Odd"]]} /></div>
      <Select label="Flow control" value={s.flow_control} onChange={(v) => set({ serial: { ...s, flow_control: v as SerialSettings["flow_control"] } })} options={[["none", "None"], ["hardware", "Hardware"], ["software", "Software"]]} />
    </>
  );
}

export function Editor() {
  const now = useStore(editing, (e) => e.now)!;
  const { kind, id, draft: d } = now;
  const isHost = kind === "host";
  const [groups, identities, keys, snippets, own] = [useItems("group"), useItems("identity"), useItems("key"), useItems("snippet"), useItems("theme")];
  const themes = useStore(library, (l) => l.themes);
  const [inherited, setInherited] = useState<Partial<Settings>>({});
  const [busy, setBusy] = useState(false);
  const [tag, setTag] = useState("");
  const parent = isHost ? d.group_id : d.parent_id;
  const set = (c: Draft) => editing.set({ now: { ...now, draft: { ...d, ...c } } });

  useEffect(() => {
    void attempt(core.data<{ settings: Settings }>("effective", { value: { label: "", address: "x", group_id: parent ?? null } })).then((e) => e && setInherited(e.settings));
  }, [parent]);
  /** Groups that may contain this one: not itself or something inside it. */
  const places = useMemo(() => {
    const path = (g: (typeof groups)[number], seen = 0): string => { const up = find("group", g.value.parent_id); return up && seen < 20 ? `${path(up, seen + 1)} / ${g.value.label}` : g.value.label; };
    const inside = (g: (typeof groups)[number], n = 0): boolean => g.id === id || (n < 20 && !!g.value.parent_id && !!find("group", g.value.parent_id) && inside(find("group", g.value.parent_id)!, n + 1));
    return groups.filter((g) => isHost || !inside(g)).map((g): Choice => [g.id, path(g)]).sort((a, b) => a[1].localeCompare(b[1]));
  }, [groups, id, isHost]);

  const text = (k: keyof Settings, v: string) => set({ [k]: v === "" ? null : v });
  const number = (k: keyof Settings, v: string) => set({ [k]: /^\d+$/.test(v) ? Number(v) : null });
  const shown = (k: keyof Settings) => (d[k] == null ? "" : String(d[k]));
  const from = (k: keyof Settings, fallback = "") => (inherited[k] == null ? fallback : `${inherited[k]} (from the group)`);
  const bool = (k: keyof Settings, label: string, fallback: boolean, hint?: string) => (
    <Select label={label} hint={hint} value={d[k] == null ? "" : String(d[k])} onChange={(v) => set({ [k]: v === "" ? null : v === "true" })} options={[["", `Default (${(inherited[k] ?? fallback) ? "on" : "off"})`], ...onOff]} />
  );
  const port = (k: "port" | "telnet_port" | "proxy_port", label: string, fallback: string) => (
    <Input label={label} value={shown(k)} onChange={(v) => /^\d{0,5}$/.test(v) && Number(v) < 65536 && number(k, v)} inputMode="numeric" placeholder={from(k, fallback)} mono />
  );
  const protocol = d.protocol ?? inherited.protocol ?? "ssh";
  const inApp = useStore(here, (h) => h.now);
  const serial = isHost && protocol === "serial";
  const protocols: Choice[] = [["ssh", "SSH"], ["mosh", inApp ? "Mosh" : "Mosh (not in browsers)"], ["telnet", "Telnet (not encrypted)"], ...(isHost && (inApp?.shell || d.protocol === "serial") ? [["serial", inApp?.shell ? "Serial port" : "Serial port (not here)"] as Choice] : [])];
  const problem = isHost ? (serial ? (d.serial_device ? null : "A serial port is needed") : d.address?.trim() ? null : "An address is needed") : d.label?.trim() ? null : "A name is needed";

  const save = async (then?: (id: string) => void) => {
    if (problem) return toast(problem + ".", { kind: "bad" });
    setBusy(true);
    try {
      const value = { ...d, label: d.label?.trim() ?? "", ...(isHost ? { address: d.address?.trim() ?? "" } : {}) };
      let saved = id;
      if (id) {
        const changed = Object.fromEntries(Object.entries(value).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(now.original[k as keyof Draft])));
        await core.update(kind, id, changed);
      } else saved = await core.create(kind, value);
      editing.set({ now: null });
      if (then && saved) {
        // The list learns of the change a moment later; what follows needs it now.
        const fresh = await core.get(kind, saved);
        library.set((l) => ({ [kind]: [...(l[kind] as { id: string }[]).filter((x) => x.id !== saved), fresh] }) as never);
        then(saved);
      }
    } catch (e) {
      report(e);
    }
    setBusy(false);
  };
  const remove = async () => {
    const name = isHost ? title(d as Host) : d.label;
    const inside = isHost ? 0 : library.value.host.filter((h) => h.value.group_id === id).length;
    if (!(await confirm({ title: `Delete “${name}”?`, text: inside ? `Its ${count(inside, "host")} will have no group.` : "This cannot be undone.", action: "Delete", danger: true }))) return;
    await attempt(core.remove(id!));
    editing.set({ now: null });
  };
  const addTag = () => { const t = tag.trim().replace(/,$/, ""); if (t && !d.tags?.includes(t)) set({ tags: [...(d.tags ?? []), t] }); setTag(""); };
  const jumps = d.jump_host_ids ?? [];

  return (
    <aside className="inspector" aria-label={id ? "Edit" : "New"}>
      <div className="inspector-head">
        <h2 className="grow cut">{id ? (isHost ? title(now.original as Host) : now.original.label) : isHost ? "New host" : "New group"}</h2>
        {isHost && <IconButton label={d.favorite ? "Remove from favourites" : "Add to favourites"} icon={Star} aria-pressed={!!d.favorite} onClick={() => set({ favorite: !d.favorite })} />}
        {id && <IconButton label="Delete" icon={Trash2} onClick={remove} />}
        <IconButton label="Close" icon={X} onClick={() => void leaveEditor()} />
      </div>
      <form className="inspector-body" id="editor" onSubmit={(e) => { e.preventDefault(); void save(); }}>
        {serial && <Serial d={d} set={set} />}
        {isHost && !serial && <div className="pair"><Input label="Address" value={d.address ?? ""} onChange={(address) => set({ address })} placeholder="server.example.com" mono autoFocus={!id} />{port("port", "Port", "22")}</div>}
        <Input label="Name" value={d.label ?? ""} onChange={(label) => set({ label })} placeholder={isHost ? d.address || "Shown instead of the address" : "Production"} autoFocus={!isHost && !id} />
        {places.length > 0 && <Select label={isHost ? "Group" : "Inside"} value={parent ?? ""} onChange={(v) => set(isHost ? { group_id: v || null } : { parent_id: v || null })} options={[["", "None"], ...places]} />}

        <h3 className="divide">Log in{isHost ? "" : " for all hosts in this group"}</h3>
        {identities.length > 0 && <Select label="Saved login" value={d.identity_id ?? ""} onChange={(v) => text("identity_id", v)} options={[["", inherited.identity_id ? `From the group: ${find("identity", inherited.identity_id)?.value.label}` : "None"], ...identities.map((i): Choice => [i.id, i.value.label || i.value.username])]} />}
        {!d.identity_id && <>
          <Input label="Username" value={shown("username")} onChange={(v) => text("username", v)} placeholder={from("username", "Asked when connecting")} mono />
          <Input label="Password" value={shown("password")} onChange={(v) => text("password", v)} placeholder={inherited.password ? "From the group" : "Asked if needed"} secret />
          <Select label="Key" value={d.key_id ?? ""} onChange={(v) => (v === "new" ? newKey((k) => set({ key_id: k })) : text("key_id", v))} options={[["", inherited.key_id ? `From the group: ${find("key", inherited.key_id)?.value.label}` : "None"], ...keys.map((k): Choice => [k.id, k.value.label]), ["new", "New key…"]]} />
        </>}

        <More key={id ?? "new"} used={usesMore(now.original)}>
        {isHost && (
          <div className="field">
            <label htmlFor="tag">Tags</label>
            <div className="input tags">
              {d.tags?.map((t) => <span key={t} className="chip">{t}<button type="button" aria-label={`Remove ${t}`} onClick={() => set({ tags: d.tags!.filter((x) => x !== t) })}><X size={12} /></button></span>)}
              <input id="tag" value={tag} onChange={(e) => setTag(e.target.value)} onBlur={addTag} placeholder={d.tags?.length ? "" : "web, staging"} autoCapitalize="off"
                onKeyDown={(e) => { if ((e.key === "Enter" && tag) || e.key === ",") e.preventDefault(), addTag(); if (e.key === "Backspace" && !tag && d.tags?.length) set({ tags: d.tags.slice(0, -1) }); }} list="tags" />
              <datalist id="tags">{[...new Set(library.value.host.flatMap((h) => h.value.tags))].map((t) => <option key={t} value={t} />)}</datalist>
            </div>
          </div>
        )}
        <div className="field">
          <span className="label">Colour</span>
          <div className="row swatches" role="radiogroup" aria-label="Colour">
            <button type="button" role="radio" aria-checked={!d.color_tag} aria-label="Default" title="Default" onClick={() => set({ color_tag: null })}><X size={14} /></button>
            {colors.map(([n, c]) => <button key={c} type="button" role="radio" aria-checked={d.color_tag === c} aria-label={n} title={n} style={{ background: c }} onClick={() => set({ color_tag: c })} />)}
          </div>
        </div>

        <Section name="Way to the server" summary={jumps.length ? `through ${count(jumps.length, "host")}` : d.proxy_host ? "through a proxy" : ""}>
          <Select label="Protocol" value={d.protocol ?? ""} onChange={(v) => text("protocol", v)} options={[["", `Default (${(inherited.protocol ?? "ssh").toUpperCase()})`], ...protocols]} />
          {protocol === "mosh" && <><p className="small faint">Keeps the terminal alive over bad networks and while you move. The server needs mosh-server.</p><Input label="mosh-server command" value={shown("mosh_command")} onChange={(v) => text("mosh_command", v)} placeholder={from("mosh_command", "mosh-server")} mono /><Input label="UDP ports" value={shown("mosh_ports")} onChange={(v) => text("mosh_ports", v)} placeholder={from("mosh_ports", "60000:61000")} mono /></>}
          {protocol === "telnet" && <><p className="note warn small">Telnet sends everything as plain text, passwords too.{inApp ? "" : " The hub could read it."}</p>{port("telnet_port", "Telnet port", "23")}</>}
          <div className="field">
            <span className="label">Through other hosts, in this order</span>
            {!jumps.length && inherited.jump_host_ids?.length ? <span className="small faint">From the group: {inherited.jump_host_ids.map((j) => title(find("host", j)?.value ?? ({ address: "?" } as Host))).join(", ")}</span> : null}
            {jumps.map((j, i) => (
              <div key={j} className="row">
                <span className="faint num" style={{ width: 16 }}>{i + 1}</span>
                <span className="grow cut">{find("host", j) ? title(find("host", j)!.value) : "Deleted host"}</span>
                <IconButton tight label="Earlier" icon={ArrowUp} disabled={!i} onClick={() => set({ jump_host_ids: jumps.with(i, jumps[i - 1]).with(i - 1, j) })} />
                <IconButton tight label="Later" icon={ArrowDown} disabled={i === jumps.length - 1} onClick={() => set({ jump_host_ids: jumps.with(i, jumps[i + 1]).with(i + 1, j) })} />
                <IconButton tight label="Remove" icon={X} onClick={() => set({ jump_host_ids: jumps.length > 1 ? jumps.filter((x) => x !== j) : null })} />
              </div>
            ))}
            <div><Button tight icon={Plus} onClick={() => openDialog(<HostPicker title="Connect through" done={([h]) => h !== id && !jumps.includes(h) && set({ jump_host_ids: [...jumps, h] })} />)}>Add host</Button></div>
          </div>
          <Select label="Proxy" value={d.proxy_kind ?? ""} onChange={(v) => text("proxy_kind", v)} options={[["", inherited.proxy_kind ? "From the group" : "None"], ["socks5", "SOCKS5"], ["http", "HTTP"]]} />
          {d.proxy_kind && <>
            <div className="pair"><Input label="Proxy address" value={shown("proxy_host")} onChange={(v) => text("proxy_host", v)} mono />{port("proxy_port", "Port", d.proxy_kind === "http" ? "8080" : "1080")}</div>
            <div className="half"><Input label="Username" value={shown("proxy_username")} onChange={(v) => text("proxy_username", v)} /><Input label="Password" value={shown("proxy_password")} onChange={(v) => text("proxy_password", v)} secret /></div>
          </>}
        </Section>

        <Section name="When connected" summary={d.tmux_session ? "tmux" : ""}>
          <Select label="Run a snippet first" value={d.startup_snippet_id ?? ""} onChange={(v) => text("startup_snippet_id", v)} options={[["", "None"], ...snippets.map((s): Choice => [s.id, s.value.label])]} />
          {!d.startup_snippet_id && <Input label="Or a command" value={shown("startup_command")} onChange={(v) => text("startup_command", v)} placeholder={from("startup_command", "cd /srv && ls")} mono />}
          <Input label="Keep the session in tmux, named" hint="The same session opens again after a lost connection, and on your other devices." value={shown("tmux_session")} onChange={(v) => text("tmux_session", v)} placeholder={from("tmux_session", "main")} mono />
          <Input label="Folder for files" value={shown("sftp_path")} onChange={(v) => text("sftp_path", v)} placeholder={from("sftp_path", "Home folder")} mono />
          <TextArea label="Environment, one NAME=value per line" mono rows={2} value={(d.env ?? []).map((e) => `${e.name}=${e.value}`).join("\n")} onChange={(v) => { const env = v.split("\n").map((l) => { const i = l.indexOf("="); return i < 0 ? { name: l, value: "" } : { name: l.slice(0, i), value: l.slice(i + 1) }; }); set({ env: v ? env : null }); }} />
        </Section>

        <Section name="Terminal">
          <Select label="Theme" value={d.theme_id ?? ""} onChange={(v) => text("theme_id", v)} options={[["", "Default"], ...own.map((t): Choice => [t.id, t.value.name]), ...themes.map((t): Choice => [t.name, t.name])]} />
          <div className="half">
            <Input label="Text size" value={shown("font_size")} onChange={(v) => /^\d{0,2}$/.test(v) && number("font_size", v)} inputMode="numeric" placeholder={from("font_size", "Default")} />
            <Select label="Cursor" value={d.cursor_style ?? ""} onChange={(v) => text("cursor_style", v)} options={[["", "Default"], ["block", "Block"], ["bar", "Bar"], ["underline", "Underline"]]} />
          </div>
          {bool("record_sessions", "Save session logs", true)}
          {bool("shell_integration", "Follow the shell", true, "Knows folders, running commands and their results.")}
        </Section>

        <Section name="Connection details">
          <div className="half">
            <Input label="Give up after (s)" value={shown("connect_timeout_secs")} onChange={(v) => number("connect_timeout_secs", v)} inputMode="numeric" placeholder={from("connect_timeout_secs", "15")} />
            <Input label="Sign of life every (s)" value={shown("keepalive_secs")} onChange={(v) => number("keepalive_secs", v)} inputMode="numeric" placeholder={from("keepalive_secs", "30")} />
          </div>
          {bool("auto_reconnect", "Connect again by itself", true)}
          {bool("agent_forwarding", "Forward the key agent", false, "The server can use your keys for further logins while you are connected. Only for servers you trust.")}
          {bool("compression", "Compress", false)}
          {bool("post_quantum", "Post-quantum key exchange", true)}
          {bool("legacy_algorithms", "Allow old, weak algorithms", false, "Only for old devices that offer nothing better.")}
        </Section>
        {isHost && <TextArea label="Notes" rows={3} value={d.notes ?? ""} onChange={(notes) => set({ notes })} />}
        </More>
        <button type="submit" hidden />
      </form>
      <div className="inspector-foot">
        <Button onClick={() => void leaveEditor()}>Cancel</Button>
        <span className="grow" />
        {isHost && <Button disabled={busy || !!problem} onClick={() => void save(connect)}>Save and connect</Button>}
        <Button kind="primary" type="submit" form="editor" disabled={busy || !!problem}>Save</Button>
      </div>
    </aside>
  );
}

