import { Download, FileDown, FolderOpen, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { android } from "../app/android";
import { attempt, closeDialog, core, pick, save, toast, vault } from "../app/core";
import { here, lookHere, readTermius } from "../app/here";
import { useStore } from "../app/store";
import type { ExportTarget, ImportSource, ImportSummary } from "../core/types";
import { product, shellApp } from "../product";
import { Button, Dialog, Input, Select, Spinner, Switch } from "../ui";

/** Far more than any of these files has. Larger ones only lie in the same folder. */
const largest = 16 << 20;
const largestTogether = 128 << 20;

const termiusHint = shellApp && !android
  ? "Install Termius on this computer, sign in and wait until your hosts appear. Then open this window again to read them directly, with passwords and keys. Or export a CSV file in Termius."
  : `Only the apps for Mac, Windows and Linux can read Termius directly, with passwords and keys. Import there and turn on Sync, and your hosts appear in this ${product.here} too. Or export a CSV file in Termius and choose it here.`;

const plural = (n: number, name: string) => `${n} ${n === 1 ? name.replace(/ies$/, "y").replace(/s$/, "") : name}`;

export function ImportDialog() {
  const [sources, setSources] = useState<ImportSource[]>([]);
  const [from, setFrom] = useState("");
  const [files, setFiles] = useState<Map<string, Uint8Array>>();
  const [password, setPassword] = useState("");
  const [tried, setTried] = useState("");
  const [found, setFound] = useState<ImportSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const termius = useStore(here, (h) => !!h.now?.termius);
  useEffect(() => {
    void core.data<ImportSource[]>("import_sources").then((l) => setSources([...l, { name: "Termius", hint: termiusHint }].sort((a, b) => a.name.localeCompare(b.name))));
    void lookHere();
  }, []);

  const work = async (read: () => Promise<ImportSummary | null>) => {
    setBusy(true);
    setError("");
    try {
      const f = await read();
      if (f) setFound(f);
    } catch (e) {
      setError((e as Error).message);
    }
    setBusy(false);
  };
  const choose = async (folder: boolean) => {
    const picked = (await pick({ folder, multiple: true })).filter((f) => f.size <= largest);
    if (!picked.length) return;
    void work(async () => {
      const map = new Map<string, Uint8Array>();
      let left = largestTogether;
      for (const f of picked) if ((left -= f.size) >= 0) map.set(f.webkitRelativePath || f.name, new Uint8Array(await f.arrayBuffer()));
      setFiles(map);
      setPassword("");
      return core.importPreview(map);
    });
  };
  const finish = async () => {
    await attempt(core.call("importFinish", "personal").then(() => toast("Imported", { kind: "ok" })));
    closeDialog();
  };

  if (found) {
    const counts = ([[found.hosts.length, "hosts"], [found.groups, "groups"], [found.identities, "identities"], [found.keys, "keys"], [found.snippets, "snippets"], [found.rules, "port forwardings"], [found.known_hosts, "known hosts"]] as const).filter(([n]) => n);
    const again = () => void work(() => core.importPreview(files!, password)).then(() => setTried(password));
    const wrong = !!tried && tried === password;
    return (
      <Dialog title={`Import from ${found.apps.join(", ")}`} onClose={closeDialog} foot={<><Button onClick={() => { setFound(null); setError(""); setPassword(""); setTried(""); }}>Back</Button><Button kind="primary" disabled={!counts.length || busy} onClick={finish}>Import</Button></>}>
        <p>{counts.length ? `Found ${counts.map(([n, name]) => plural(n, name)).join(", ")}.` : "Nothing new was found."}{found.already_there > 0 && ` ${plural(found.already_there, "hosts")} ${found.already_there === 1 ? "is" : "are"} in your vault already.`}</p>
        {found.locked && files && (
          <form className="col" onSubmit={(e) => { e.preventDefault(); again(); }}>
            <div className="row" style={{ alignItems: "flex-end" }}>
              <div className="grow"><Input label="Password of the other app" value={password} onChange={setPassword} secret autoComplete="off" /></div>
              <Button type="submit" disabled={!password || busy}>Read again</Button>
            </div>
            <p className={"small " + (error || wrong ? "bad" : "soft")} role={error || wrong ? "alert" : undefined}>{error || (wrong ? "This password does not open them. Try another one, or import without them." : "Its saved passwords are protected. Enter the master password you chose there, or import without them.")}</p>
          </form>
        )}
        {found.hosts.length > 0 && <ul className="list mono small soft" style={{ maxHeight: 220, overflow: "auto" }}>{found.hosts.map((h, i) => <li key={i}>{h}</li>)}</ul>}
        {found.warnings.length > 0 && <div className="note warn"><TriangleAlert size={16} aria-hidden /><div>{found.warnings.slice(0, 8).map((w) => <div key={w}>{w}</div>)}{found.warnings.length > 8 && <div>And {found.warnings.length - 8} more.</div>}</div></div>}
      </Dialog>
    );
  }
  return (
    <Dialog title="Import" onClose={closeDialog} foot={<><Button onClick={closeDialog}>Cancel</Button>{!android && <Button icon={FolderOpen} disabled={busy} onClick={() => void choose(true)}>Choose a folder</Button>}<Button kind="primary" icon={FileDown} disabled={busy} onClick={() => void choose(false)}>Choose files</Button></>}>
      <p className="soft">Choose files that another app saved or exported: one, several, {android ? "" : "a whole folder "}or a ZIP archive. What they are is found out by itself. They are read in this {product.here} and go nowhere else.</p>
      {termius && <div className="row"><span className="grow">Termius is on this computer.<br /><span className="small faint">Hosts, groups, passwords, keys, snippets and port forwardings are read. Nothing changes in Termius.</span></span><Button disabled={busy} onClick={() => void work(() => (setFiles(undefined), readTermius()))}>Read Termius</Button></div>}
      <Select label="Where do I find the files of…" value={from} onChange={setFrom} options={[["", "Choose an app"], ...sources.map((s): [string, string] => [s.name, s.name])]} hint={sources.find((s) => s.name === from)?.hint} />
      {busy && <Spinner label="Reading" />}
      {error && <p className="bad small" role="alert">{error}</p>}
    </Dialog>
  );
}

export function ExportDialog() {
  const [targets, setTargets] = useState<ExportTarget[]>([]);
  const [format, setFormat] = useState("everything");
  const [secrets, setSecrets] = useState(false);
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const locked = useStore(vault, (v) => v.status.password);
  useEffect(() => void core.data<ExportTarget[]>("export_targets").then(setTargets), []);
  const go = async () => {
    setBusy(true);
    try {
      const f = await core.call<{ name: string; data: Uint8Array<ArrayBuffer> }>("exportFiles", "personal", format, secrets, password);
      save(new Blob([f.data]), f.name);
      closeDialog();
    } catch (e) {
      setError((e as Error).message);
    }
    setBusy(false);
  };
  return (
    <Dialog title="Export" onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" icon={Download} disabled={busy || (secrets && locked && !password)}>Save file</Button></>}>
      <Select label="For" value={format} onChange={setFormat} options={targets.map((t) => [t.format, t.name])} hint={targets.find((t) => t.format === format)?.hint} />
      {format !== "known_hosts" && <Switch label="With passwords and private keys" value={secrets} onChange={(v) => { setSecrets(v); setPassword(""); setError(""); }} />}
      {secrets && format !== "known_hosts" && <div className="note warn"><TriangleAlert size={16} aria-hidden /><div>The file is not encrypted. Everybody who gets it can use your servers. Delete it as soon as you are done. For a safe copy, use Back up instead.</div></div>}
      {secrets && locked && <Input label="Vault password" value={password} onChange={(v) => { setPassword(v); setError(""); }} secret autoComplete="current-password" />}
      {error && <p className="bad small" role="alert">{error}</p>}
    </Dialog>
  );
}
