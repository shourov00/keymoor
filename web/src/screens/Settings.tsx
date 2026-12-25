import { Download, FileDown, KeyRound, LogOut, MonitorSmartphone, Plus, RotateCcw, Trash2, Upload } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { lockChoices } from "../app/Gate";
import { ago, attempt, closeDialog, confirm, core, defaultTheme, library, openDialog, pick, preferences, report, save, setPreference, toast, useItems, usePreference, vault, type Preferences } from "../app/core";
import { shortcuts, shortcutText } from "../app/sessions";
import { useStore } from "../app/store";
import { hub, type HubSession } from "../core/hub";
import type { HighlightRule, Theme } from "../core/types";
import { product, shellApp } from "../product";
import { Button, Dialog, IconButton, Input, Segments, Select, Switch } from "../ui";
import { ImportDialog } from "./Import";
import { Header } from "./parts";
import { Devices } from "./Devices";
import { SecurityCheck } from "./Security";
import { SyncSettings } from "./Sync";

type Flag = { [K in keyof Preferences]: Preferences[K] extends boolean ? K : never }[keyof Preferences];
function Toggle({ name, label, hint }: { name: Flag; label: string; hint?: string }) {
  const value = usePreference(name);
  return <Switch label={label} hint={hint} value={value} onChange={(v) => void setPreference(name, v)} />;
}
function Part({ name, children, about }: { name: string; children: ReactNode; about?: string }) {
  return <section className="part"><div><h2>{name}</h2>{about && <p className="small faint">{about}</p>}</div><div className="col" style={{ gap: 14 }}>{children}</div></section>;
}

export function Preview({ theme: t }: { theme: Theme }) {
  const c = (i: number, text: string) => <span style={{ color: t.ansi[i] }}>{text}</span>;
  return (
    <span className="themepreview mono" style={{ background: t.background, color: t.foreground }} aria-hidden>
      <span>{c(2, "web-1")}:{c(4, "~/app")}$ ls</span>
      <span>{c(12, "src")}  {c(2, "run.sh")}  notes</span>
      <span>{c(1, "error")} {c(3, "warn")} {c(5, "info")} <i style={{ background: t.cursor }} /></span>
    </span>
  );
}
function ThemePicker({ field, title, dark }: { field: "darkTheme" | "lightTheme"; title: string; dark: boolean }) {
  const own = useItems("theme");
  const builtin = useStore(library, (l) => l.themes);
  const [query, set] = useState("");
  const all = [...own.map((o) => ({ id: o.id, t: o.value })), ...builtin.map((t) => ({ id: t.name, t }))].filter((x) => x.t.name.toLowerCase().includes(query.toLowerCase()));
  const now = usePreference(field) || defaultTheme().name;
  all.sort((a, b) => Number(b.t.is_dark === dark) - Number(a.t.is_dark === dark));
  return (
    <Dialog title={title} wide onClose={closeDialog} foot={<><Button icon={Upload} onClick={importTheme}>Import theme</Button><span className="grow" /><Button kind="primary" onClick={closeDialog}>Done</Button></>}>
      <Input value={query} onChange={set} placeholder="Search themes" aria-label="Search themes" />
      <div className="themes" role="radiogroup" aria-label={title}>
        {all.map(({ id, t }) => (
          <button key={id} type="button" role="radio" aria-checked={now === id} onClick={() => void setPreference(field, id)}><Preview theme={t} /><span className="cut small">{t.name}</span></button>
        ))}
      </div>
    </Dialog>
  );
}
async function importTheme() {
  const [f] = await pick({ accept: ".itermcolors,.json,.conf,.txt,.theme,.toml,.yaml,.yml" });
  if (!f) return;
  const t = await attempt(f.text().then((text) => core.data<Theme | null>("parse_theme", { name: f.name.replace(/\.\w+$/, ""), text })));
  if (t) await attempt(core.create("theme", t).then(() => toast(`Added “${t.name}”`, { kind: "ok" })));
  else if (t === null) toast("No colours were found in this file.", { kind: "bad" });
}
function ThemeRow({ field, label, dark }: { field: "darkTheme" | "lightTheme"; label: string; dark: boolean }) {
  const id = usePreference(field);
  const own = useItems("theme");
  const builtin = useStore(library, (l) => l.themes);
  const t = own.find((o) => o.id === id)?.value ?? builtin.find((t) => t.name === id) ?? builtin.find((t) => t.is_dark === dark);
  if (!t) return null;
  return <button type="button" className="themerow" onClick={() => openDialog(<ThemePicker field={field} title={label} dark={dark} />)}><Preview theme={t} /><span className="grow"><span className="small faint">{label}</span><br />{t.name}</span><span className="btn tight">Change</span></button>;
}

function Rules() {
  const [rules, set] = useState(preferences.value.highlightRules);
  const [bad, setBad] = useState<string[]>([]);
  const put = (i: number, c: Partial<(typeof rules)[number]>) => set(rules.map((r, j) => (j === i ? { ...r, ...c } : r)));
  const keep = async () => {
    const wrong = await core.data<string[]>("set_rules", { rules: rules.map(({ ignoreCase, ...r }) => ({ ...r, ignore_case: ignoreCase })) });
    if (wrong.length) return setBad(wrong);
    await setPreference("highlightRules", rules);
    closeDialog();
  };
  const reset = async () => set((await core.data<HighlightRule[]>("default_rules")).map(({ ignore_case, ...r }) => ({ ...r, ignoreCase: ignore_case })));
  return (
    <Dialog title="Highlighted words" wide onClose={closeDialog} foot={<><Button icon={RotateCcw} onClick={reset}>Defaults</Button><Button icon={Plus} onClick={() => set([...rules, { name: "New rule", pattern: "", color: "#E9B44C", ignoreCase: true, enabled: true }])}>Add</Button><span className="grow" /><Button onClick={closeDialog}>Cancel</Button><Button kind="primary" onClick={keep}>Save</Button></>}>
      <p className="soft small">Text in the terminal that matches a pattern (a regular expression) is coloured, unless the program coloured it already.</p>
      <ul className="list col">{rules.map((r, i) => (
        <li key={i} className="rule">
          <input type="checkbox" className="check" aria-label="On" checked={r.enabled} onChange={(e) => put(i, { enabled: e.target.checked })} />
          <input type="color" aria-label="Colour" value={r.color} onChange={(e) => put(i, { color: e.target.value })} />
          <input className="input" aria-label="Name" value={r.name} onChange={(e) => put(i, { name: e.target.value })} />
          <input className="input mono" aria-label="Pattern" value={r.pattern} aria-invalid={bad.includes(r.name) || undefined} onChange={(e) => (put(i, { pattern: e.target.value }), setBad([]))} />
          <Button tight kind="quiet" aria-pressed={r.ignoreCase} title="Ignore upper and lower case" onClick={() => put(i, { ignoreCase: !r.ignoreCase })}>Aa</Button>
          <IconButton tight label="Delete" icon={Trash2} onClick={() => set(rules.filter((_, j) => j !== i))} />
        </li>
      ))}</ul>
      {bad.length > 0 && <p className="bad small">Not a valid pattern: {bad.join(", ")}</p>}
    </Dialog>
  );
}
function PasswordDialog({ has }: { has: boolean }) {
  const [old, setOld] = useState("");
  const [password, set] = useState("");
  const [again, setAgain] = useState("");
  const [error, setError] = useState("");
  const go = () => {
    if (password && password.length < 8) return setError("At least 8 characters");
    if (password !== again) return setError("The two are different");
    void core.call("setPassword", has ? old : null, password || null).then(() => (closeDialog(), toast(password ? "Password set" : "Password removed", { kind: "ok" })), (e) => setError(e.message));
  };
  return (
    <Dialog title={has ? "Change vault password" : "Set a vault password"} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={has ? !old : !password}>{has && !password ? "Remove password" : "Save"}</Button></>}>
      {has && <Input label="Current password" value={old} onChange={setOld} secret autoComplete="current-password" />}
      <Input label="New password" value={password} onChange={(v) => { set(v); setError(""); }} secret hint={has ? `Leave it empty to use the vault without a password in this ${product.here}.` : "Nobody can reset it for you."} />
      <Input label="Repeat it" value={again} onChange={(v) => { setAgain(v); setError(""); }} secret error={error} />
    </Dialog>
  );
}
function BackupDialog({ file }: { file?: File }) {
  const [phrase, set] = useState("");
  const [logs, setLogs] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    try {
      if (file) {
        await core.call("restoreBackup", "personal", new Uint8Array(await file.arrayBuffer()), phrase);
        toast("Backup restored", { kind: "ok" });
      } else save(new Blob([await core.call<Uint8Array<ArrayBuffer>>("exportBackup", ["personal"], phrase, logs)]), `${product.name}-${new Date().toISOString().slice(0, 10)}.backup`);
      closeDialog();
    } catch (e) {
      setError((e as Error).message);
    }
    setBusy(false);
  };
  return (
    <Dialog title={file ? "Restore backup" : "Back up the vault"} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={busy || phrase.length < (file ? 1 : 8)}>{file ? "Restore" : "Save file"}</Button></>}>
      <p className="soft">{file ? "What is in the backup is added to your vault. Newer changes in the vault stay." : "One file with everything in your vault, encrypted with a passphrase you choose. You need it to restore the file."}</p>
      <Input label="Passphrase" value={phrase} onChange={(v) => { set(v); setError(""); }} secret error={error} hint={file ? undefined : "At least 8 characters"} />
      {!file && <Switch label="With session logs" value={logs} onChange={setLogs} />}
    </Dialog>
  );
}
function Browsers() {
  const [list, set] = useState<HubSession[]>([]);
  const load = () => void hub<HubSession[]>("sessions").then(set, () => {});
  useEffect(load, []);
  const end = async (s: HubSession) => {
    if (s.this && !(await confirm({ title: `Sign out this ${product.here}?`, text: "Open terminals end. Your vault stays here, but you need the hub’s key to use it again.", action: "Sign out", danger: true }))) return;
    await attempt(hub(`sessions/${s.id}`, { method: "DELETE" }));
    if (s.this) location.reload();
    else load();
  };
  return (
    <ul className="list">{list.map((s) => (
      <li key={s.id} className="item" style={{ padding: "6px 0" }}><MonitorSmartphone size={18} className="faint" aria-hidden /><span className="grow"><div className="cut">{s.label} {s.this && <span className="chip accent">This {product.here}</span>}</div><div className="sub num">Used {ago(s.seen)}</div></span><Button tight icon={LogOut} onClick={() => void end(s)}>Sign out</Button></li>
    ))}</ul>
  );
}
function LogSettings() {
  const [on, set] = useState<boolean>();
  useEffect(() => void core.data<boolean>("keeps_logs").then(set, () => {}), []);
  const change = async (v: boolean) => {
    if (!v && !(await confirm({ title: "Stop saving logs?", text: "All logs are deleted on every device, also those with a bookmark. This cannot be undone.", action: "Stop and delete logs", danger: true }))) return;
    await attempt(core.data("set_keeps_logs", { flag: v }).then(() => set(v)));
  };
  return on === undefined ? null : <Switch label="Save session logs" hint="The last session of every host is kept, and every session with a bookmark. A host can be left out in its own settings." value={on} onChange={(v) => void change(v)} />;
}
async function exportHosts(kind: "csv" | "ssh") {
  if (kind === "csv") {
    const text = await attempt(core.data<string>("export_csv", { flag: false }));
    if (text !== undefined) save(new Blob([text], { type: "text/csv" }), "hosts.csv");
  } else {
    const text = await attempt(core.data<string>("export_ssh_config"));
    if (text !== undefined) save(new Blob([text], { type: "text/plain" }), "config");
  }
}

export function Settings() {
  const p = useStore(preferences, (p) => p);
  const { status } = useStore(vault, (v) => v);
  const own = useItems("theme");
  const [size, setSize] = useState("");
  return (
    <div className="page settings">
      <Header name="Settings" />
      <Part name="Look">
        <Segments label="Appearance" value={p.appearance} onChange={(v) => void setPreference("appearance", v)} options={[{ value: "system", label: "Like the system" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
      </Part>
      <Part name="Terminal colours">
        <ThemeRow field="darkTheme" label={p.themeFollowsSystem ? "Theme when dark" : "Theme"} dark />
        <Toggle name="themeFollowsSystem" label="Another theme when the look is light" />
        {p.themeFollowsSystem && <ThemeRow field="lightTheme" label="Theme when light" dark={false} />}
        {own.length > 0 && <div className="row wrap">{own.map((t) => <span key={t.id} className="chip">{t.value.name}<button type="button" aria-label={`Delete ${t.value.name}`} onClick={() => void attempt(core.remove(t.id, t.vault))}>×</button></span>)}</div>}
        <Select label="Minimum contrast" hint="Makes text readable that a program printed in a colour close to the background." value={String(p.minimumContrast)} onChange={(v) => void setPreference("minimumContrast", Number(v))} options={[["1", "As the theme says"], ["3", "Better (3:1)"], ["4.5", "Good (4.5:1)"], ["7", "High (7:1)"]]} />
        <Toggle name="brightBold" label="Bold text in bright colours" />
        <div className="row"><div className="grow"><Toggle name="highlight" label="Highlight words" hint="Errors, warnings, addresses and more." /></div><Button tight onClick={() => openDialog(<Rules />)}>Rules</Button></div>
      </Part>
      <Part name="Terminal text">
        <div className="half">
          <Input label="Font" value={p.fontName} onChange={(v) => void setPreference("fontName", v)} placeholder="JetBrains Mono" hint="Any font installed on this device" />
          <Input label="Size" value={size || String(p.fontSize)} inputMode="numeric" onChange={(v) => { if (!/^\d{0,2}$/.test(v)) return; setSize(v); const n = Number(v); if (n >= 6 && n <= 40) void setPreference("fontSize", n); }} onBlur={() => setSize("")} />
        </div>
        <Segments label="Cursor" value={p.cursor} onChange={(v) => void setPreference("cursor", v)} options={[{ value: "block", label: "Block" }, { value: "bar", label: "Bar" }, { value: "underline", label: "Underline" }]} />
        <Toggle name="cursorBlinks" label="Cursor blinks" />
        <Select label="Lines to keep" value={String(p.lineLimit)} onChange={(v) => void setPreference("lineLimit", Number(v))} options={[...new Set([1000, 10000, 50000, 100000, p.lineLimit])].sort((a, b) => a - b).map((n): [string, string] => [String(n), n.toLocaleString()])} />
        <Select label="Bell" value={p.bell} onChange={(v) => void setPreference("bell", v as Preferences["bell"])} options={[["none", "Off"], ["flash", "Flash"], ["sound", "Sound"], ["both", "Flash and sound"]]} />
      </Part>
      <Part name="Typing">
        <Toggle name="suggestions" label="Suggestions" hint="From your history, snippets, folders on the server and common commands." />
        {p.suggestions && <Toggle name="suggestWhileTyping" label="While typing" hint="Otherwise only when you ask for them." />}
        <Toggle name="copyOnSelect" label="Copy what is selected" />
        <Toggle name="rightClickPastes" label="Right click pastes" />
        <Toggle name="confirmMultilinePaste" label="Ask before pasting several lines" />
        <Toggle name="optionIsMeta" label="Option key is Meta" hint="On a Mac or iPad keyboard." />
        <Toggle name="remoteClipboard" label="Servers may copy to the clipboard" hint="Used by tmux, vim and others. They can never read it." />
      </Part>
      <Part name="Sessions">
        <Toggle name="colorTabs" label="A colour for each terminal" hint="A host or group with a colour of its own keeps it." />
        <Toggle name="confirmClose" label="Ask before closing an open connection" />
        <Toggle name="restoreTabs" label="Open the last tabs again at the start" />
        <Toggle name="keepHistory" label="Keep the commands I run" />
        <Toggle name="notifyWhenDone" label="Tell me when a long command is done" hint="While this tab is in the background." />
      </Part>
      <Part name="Logs" about="What was on the screen of a terminal, encrypted like the rest of the vault."><LogSettings /></Part>
      <Part name="Vault" about="Everything in it is encrypted before it is stored.">
        <div className="row"><span className="grow">{status.password ? "Protected by a password" : `No password: this ${product.here} opens it by itself`}</span><Button icon={KeyRound} onClick={() => openDialog(<PasswordDialog has={status.password} />)}>{status.password ? "Change" : "Set password"}</Button></div>
        {status.password && <Select label="Lock when not used" value={String(status.lockAfter)} onChange={(v) => void attempt(core.call("setLockAfter", Number(v)))} options={lockChoices} />}
        <div className="row wrap"><Button icon={Download} onClick={() => openDialog(<BackupDialog />)}>Back up</Button><Button icon={Upload} onClick={async () => { const [file] = await pick(); if (file) openDialog(<BackupDialog file={file} />); }}>Restore</Button></div>
      </Part>
      <Part name="Security check" about="What could be safer in your vault."><SecurityCheck /></Part>
      <Part name="Sync" about="The same vault on every device you sign in on."><SyncSettings /></Part>
      <Part name="Devices" about="Where you are signed in with Google, and what happened there."><Devices /></Part>
      <Part name="Hosts from and to other apps">
        <div className="row wrap"><Button icon={FileDown} onClick={() => openDialog(<ImportDialog />)}>Import</Button><Button icon={Download} onClick={() => void exportHosts("csv").catch(report)}>Save as CSV</Button><Button icon={Download} onClick={() => void exportHosts("ssh").catch(report)}>Save as SSH config</Button></div>
        <p className="small faint">Saved files hold no passwords.</p>
      </Part>
      {!shellApp && <Part name="Signed-in browsers" about="Who may use this hub to reach your servers."><Browsers /></Part>}
      <Part name="Keyboard"><dl className="keys">{shortcuts.map((s) => <div key={s.name}><dt>{s.name}</dt><dd><kbd>{shortcutText(s)}</kbd></dd></div>)}</dl></Part>
    </div>
  );
}
