import { Braces, CircleCheck, CircleX, Copy, Play, Plus, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { attempt, closeDialog, confirm, copy, core, find, openDialog, report, title, toast, useItems } from "../app/core";
import { leaves } from "../app/layout";
import { activeSession, activeTab, sessions, type Session } from "../app/sessions";
import type { Entry, Snippet } from "../core/types";
import { Button, Dialog, Empty, IconButton, Input, SearchField, Segments, Select, Spinner, Switch, TextArea } from "../ui";
import { Header, HostPicker, More, NameDialog } from "./parts";

type Variable = { name: string; default_value: string };
type Target = "session" | "panes" | "tabs" | "hosts";

/** Runs in the showing terminal or on chosen hosts, asking for the snippet's variables. */
export async function runSnippet(s: Entry<Snippet>, how: "run" | "paste" | "ask" = "ask", hosts?: string[]) {
  const v = s.value;
  const session = activeSession();
  const variables = await core.data<Variable[]>("variables", { text: v.script });
  const target: Target = hosts || !session ? "hosts" : "session";
  const paste = how === "paste" || (how === "ask" && v.paste_only);
  if (target === "session" && !variables.length) return session!.insert(v.script, !paste);
  openDialog(<RunDialog script={v.script} label={v.label} variables={variables} start={target} paste={paste} hosts={hosts ?? v.target_host_ids.filter((h) => find("host", h))} />);
}
export function runCommand(hosts: string[]) {
  openDialog(<RunDialog script="" label="Run a command" variables={[]} start="hosts" paste={false} hosts={hosts} />);
}
function RunDialog({ script, label, variables, start, paste, hosts }: { script: string; label: string; variables: Variable[]; start: Target; paste: boolean; hosts: string[] }) {
  const [values, set] = useState(Object.fromEntries(variables.map((v) => [v.name, v.default_value])));
  const [free, setFree] = useState(script);
  const [target, setTarget] = useState<Target>(start);
  
  const [only, setOnly] = useState(paste);
  const [shown, show] = useState(script);
  useEffect(() => void core.data<string>("render", { text: script || free, values: Object.entries(values).map(([name, value]) => ({ name, value })) }).then(show), [values, free]);
  const session = activeSession();
  const tab = activeTab();
  const go = async () => {
    const command = script ? shown : free;
    if (!command.trim()) return;
    if (await core.data<boolean>("is_destructive", { text: command })) {
      if (!(await confirm({ title: "Run this command?", text: `“${command.slice(0, 200)}” can delete or overwrite data.`, action: only ? "Insert" : "Run", danger: true }))) return;
    }
    if (target === "hosts") return openDialog(<Results command={command} label={label} hosts={hosts} />);
    const list: Session[] = target === "session" ? (session ? [session] : []) : target === "panes" ? (tab ? leaves(tab.tree) : []) : sessions();
    closeDialog();
    for (const s of list) if (s.connected) s.insert(command, !only);
  };
  return (
    <Dialog title={label} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" icon={Play} disabled={(target === "hosts" && !hosts.length) || !(script || free.trim())}>{only && target !== "hosts" ? "Insert" : "Run"}</Button></>}>
      {!script && <TextArea label="Command" mono rows={3} value={free} onChange={setFree} autoFocus onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) e.preventDefault(), void go(); }} />}
      {variables.map((v, i) => <Input key={v.name} label={v.name} value={values[v.name]} onChange={(x) => set({ ...values, [v.name]: x })} mono autoFocus={!i} />)}
      {script && <pre className="code mono">{shown}</pre>}
      {session && <Select label="Where" value={target} onChange={(v) => setTarget(v as Target)} options={[["session", `In this terminal (${session.name})`], ["panes", "In all panes of this tab"], ["tabs", "In all open terminals"], ["hosts", "On chosen hosts, without a terminal"]]} />}
      {target === "hosts" ? (
        <div className="row"><span className="grow cut soft">{hosts.length ? hosts.map((h) => title(find("host", h)!.value)).join(", ") : "No hosts chosen"}</span>
          <Button onClick={() => openDialog(<HostPicker title="Run on" action="Choose" multiple chosen={hosts} done={(ids) => openDialog(<RunDialog script={script} label={label} variables={variables.map((v) => ({ ...v, default_value: values[v.name] }))} start="hosts" paste={only} hosts={ids} key={ids.join()} />)} />)}>Choose hosts</Button></div>
      ) : <Switch label="Only put it at the prompt" value={only} onChange={setOnly} />}
    </Dialog>
  );
}

type Result = { state: "waiting" | "running" } | { state: "done"; code: number | null; text: string } | { state: "failed"; text: string };
function Results({ command, label, hosts }: { command: string; label: string; hosts: string[] }) {
  const [results, set] = useState<Record<string, Result>>(() => Object.fromEntries(hosts.map((h) => [h, { state: "waiting" }])));
  const [open, setOpen] = useState<string | null>(hosts.length === 1 ? hosts[0] : null);
  useEffect(() => {
    let stopped = false;
    const next = hosts.values();
    const put = (h: string, r: Result) => !stopped && set((all) => ({ ...all, [h]: r }));
    const work = async () => {
      for (const h of next) {
        if (stopped) return;
        put(h, { state: "running" });
        await core.run(h, command).then((r) => put(h, { state: "done", ...r }), (e) => put(h, { state: "failed", text: e.message }));
      }
    };
    // A few at a time, so a long list does not ask for everything at once.
    for (let i = 0; i < 8; i++) void work();
    return () => void (stopped = true);
  }, []);
  const good = hosts.filter((h) => { const r = results[h]; return r.state === "done" && r.code === 0; }).length;
  const finished = hosts.filter((h) => ["done", "failed"].includes(results[h].state)).length;
  const all = hosts.map((h) => { const r = results[h]; return `## ${title(find("host", h)!.value)}\n${"text" in r ? r.text : ""}`; }).join("\n");
  return (
    <Dialog title={label} wide onClose={closeDialog} foot={<><span className="grow small soft num">{finished < hosts.length ? `${finished} of ${hosts.length} finished` : `${good} of ${hosts.length} succeeded`}</span><Button icon={Copy} onClick={() => void copy(all)}>Copy all</Button><Button kind="primary" onClick={closeDialog}>Done</Button></>}>
      <pre className="code mono">{command}</pre>
      <ul className="list">
        {hosts.map((h) => {
          const r = results[h];
          const ok = r.state === "done" && r.code === 0;
          return (
            <li key={h}>
              <button type="button" className="item" aria-expanded={open === h} onClick={() => setOpen(open === h ? null : h)}>
                {r.state === "running" ? <Spinner /> : r.state === "waiting" ? <span className="dot" /> : ok ? <CircleCheck size={18} color="var(--ok)" /> : <CircleX size={18} color="var(--bad)" />}
                <span className="cut" style={{ minWidth: 120 }}>{title(find("host", h)?.value ?? ({ address: "?" } as never))}</span>
                <span className="grow cut mono small faint">{"text" in r ? r.text.trim().split("\n").at(-1) : ""}</span>
                {r.state === "done" && r.code !== 0 && <span className="chip bad num">{r.code ?? "no code"}</span>}
              </button>
              {open === h && "text" in r && <pre className="code mono output">{r.text || "It printed nothing."}</pre>}
            </li>
          );
        })}
      </ul>
    </Dialog>
  );
}

const blank: Snippet = { label: "", script: "", folder_id: null, tags: [], target_host_ids: [], paste_only: false, sort_order: 0 };
export function Snippets() {
  const all = useItems("snippet");
  const folders = useItems("snippet_folder");
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState("");
  const [edit, setEdit] = useState<{ id: string | null; value: Snippet } | null>(null);
  const [variables, setVariables] = useState<Variable[]>([]);
  useEffect(() => void (edit && core.data<Variable[]>("variables", { text: edit.value.script }).then(setVariables)), [edit?.value.script]);
  const shown = useMemo(() => {
    const w = query.toLowerCase().split(/\s+/);
    return all.filter((s) => (!folder || s.value.folder_id === folder) && w.every((x) => `${s.value.label} ${s.value.script} ${s.value.tags.join(" ")}`.toLowerCase().includes(x)));
  }, [all, query, folder]);
  const old = edit?.id ? all.find((s) => s.id === edit.id)?.value : blank;
  const isDirty = !!edit && JSON.stringify(old) !== JSON.stringify(edit.value);
  const leave = async () => !isDirty || confirm({ title: "Discard your changes?", text: "What you changed in this snippet has not been saved.", action: "Discard", danger: true });
  const open = async (e: { id: string | null; value: Snippet } | null) => (await leave()) && setEdit(e);
  const set = (c: Partial<Snippet>) => setEdit((e) => e && { ...e, value: { ...e.value, ...c } });
  const save = async () => {
    const e = edit!;
    if (!e.value.script.trim()) return;
    const value = { ...e.value, label: e.value.label.trim() || e.value.script.trim().split("\n")[0].slice(0, 60) };
    try {
      if (e.id) await core.update("snippet", e.id, value);
      else await core.create("snippet", value);
      setEdit(null);
      toast("Snippet saved", { kind: "ok" });
    } catch (x) {
      report(x);
    }
  };
  const chooseFolder = (v: string) => {
    if (v !== "new") return set({ folder_id: v || null });
    openDialog(<NameDialog title="New folder" label="Name" action="Create" done={async (label) => set({ folder_id: await core.create("snippet_folder", { label, sort_order: 0 }) })} />);
  };
  return (
    <div className="split">
      <div className="page">
        <Header name="Snippets"><SearchField value={query} onChange={setQuery} placeholder="Search snippets" /><Button kind="primary" icon={Plus} onClick={() => void open({ id: null, value: { ...blank, folder_id: folder || null } })}>New snippet</Button></Header>
        {folders.length > 0 && <div className="filters"><Segments label="Folder" value={folder} onChange={setFolder} options={[{ value: "", label: "All" }, ...folders.map((f) => ({ value: f.id, label: f.value.label }))]} /></div>}
        {!all.length ? (
          <Empty icon={Braces} title="Commands you use again and again" action={<Button kind="primary" icon={Plus} onClick={() => void open({ id: null, value: blank })}>New snippet</Button>}>Save them once, then run them in a terminal or on many servers together. Write {"{{name}}"} where something changes and you are asked for it.</Empty>
        ) : (
          <ul className="list rows">
            {shown.map((s) => (
              <li key={s.id} className="item" aria-current={edit?.id === s.id || undefined}>
                <button type="button" className="grow" onClick={() => void open({ id: s.id, value: s.value })}>
                  <div className="row"><span className="cut">{s.value.label}</span>{s.value.tags.map((t) => <span key={t} className="chip">{t}</span>)}</div>
                  <div className="cut mono small faint">{s.value.script.split("\n").join(" ↵ ")}</div>
                </button>
                <Button tight icon={Play} onClick={() => void runSnippet(s)}>Run</Button>
              </li>
            ))}
            {!shown.length && <Empty icon={Braces} title="No snippet matches" />}
          </ul>
        )}
      </div>
      {edit && (
        <aside className="inspector" aria-label="Snippet">
          <div className="inspector-head">
            <h2 className="grow cut">{edit.id ? old?.label : "New snippet"}</h2>
            {edit.id && <IconButton label="Delete" icon={Trash2} onClick={async () => { if (await confirm({ title: `Delete “${old?.label}”?`, text: "This cannot be undone.", action: "Delete", danger: true })) { await attempt(core.remove(edit.id!)); setEdit(null); } }} />}
            <IconButton label="Close" icon={X} onClick={() => void open(null)} />
          </div>
          <form id="snippet" className="inspector-body" onSubmit={(e) => { e.preventDefault(); void save(); }}>
            <Input label="Name" value={edit.value.label} onChange={(label) => set({ label })} placeholder="Restart the web server" autoFocus={!edit.id} />
            <TextArea label="Script" mono rows={9} value={edit.value.script} onChange={(script) => set({ script })} placeholder={"sudo systemctl restart {{service:nginx}}"} hint={variables.length ? `Asks for: ${variables.map((v) => v.name + (v.default_value ? ` (${v.default_value})` : "")).join(", ")}` : "{{name}} or {{name:default}} asks for a value."} />
            <More key={edit.id ?? "new"} used={!!old && (!!old.folder_id || old.tags.length > 0 || old.paste_only || old.target_host_ids.length > 0)}>
            <Select label="Folder" value={edit.value.folder_id ?? ""} onChange={chooseFolder} options={[["", "None"], ...folders.map((f): [string, string] => [f.id, f.value.label]), ["new", "New folder…"]]} />
            <Input label="Tags" value={edit.value.tags.join(", ")} onChange={(t) => set({ tags: t.split(",").map((x, i, a) => (i < a.length - 1 ? x.trim() : x.trimStart())).filter((x, i, a) => x || i === a.length - 1).slice(0, 20) })} onBlur={() => set({ tags: edit.value.tags.map((t) => t.trim()).filter(Boolean) })} />
            <Switch label="Only put it at the prompt" hint="So you can change it before it runs." value={edit.value.paste_only} onChange={(paste_only) => set({ paste_only })} />
            <div className="field"><span className="label">Usual hosts</span><div className="row"><span className="grow cut small soft">{edit.value.target_host_ids.map((h) => find("host", h)).filter(Boolean).map((h) => title(h!.value)).join(", ") || "None"}</span><Button tight onClick={() => openDialog(<HostPicker title="Usual hosts" action="Choose" multiple chosen={edit.value.target_host_ids} done={(target_host_ids) => set({ target_host_ids })} />)}>Choose</Button></div></div>
            </More>
          </form>
          <div className="inspector-foot"><Button onClick={() => void open(null)}>Cancel</Button><span className="grow" /><Button type="submit" form="snippet" kind="primary" disabled={!edit.value.script.trim()}>Save</Button></div>
        </aside>
      )}
    </div>
  );
}

