import { Copy, Download, Ellipsis, FileKey, KeyRound, Pencil, Plus, Send, ShieldCheck, Trash2, UserRound } from "lucide-react";
import { useState } from "react";
import { attempt, closeDialog, confirm, copy, core, count, find, library, openDialog, openMenu, pick, report, save, title, toast, useItems } from "../app/core";
import { here } from "../app/here";
import { useStore } from "../app/store";
import { makeUsbKey } from "../app/usb";
import { Fingerprint } from "../app/Ask";
import type { Entry, Identity, KeyInfo, SshKey } from "../core/types";
import { Button, Dialog, Empty, IconButton, Input, menuAt, SearchField, Segments, Select, Switch, TextArea } from "../ui";
import { Header, HostPicker } from "./parts";

const types: [string, string][] = [["ed25519", "Ed25519 (recommended)"], ["ecdsa_p256", "ECDSA P-256"], ["ecdsa_p384", "ECDSA P-384"], ["ecdsa_p521", "ECDSA P-521"], ["rsa4096", "RSA 4096, for old servers"], ["rsa3072", "RSA 3072"], ["ml_dsa44_ed25519", "ML-DSA + Ed25519, post-quantum, for very new servers"]];

const onUsb: [string, string][] = [["usb_ed25519", "Security key on USB, Ed25519"], ["usb_ecdsa", "Security key on USB, ECDSA, for older ones"]];

export function newKey(then?: (id: string) => void) {
  openDialog(<NewKey then={then} />);
}
function NewKey({ then }: { then?: (id: string) => void }) {
  const [mode, setMode] = useState<"make" | "import">("make");
  const [name, setName] = useState("");
  const [type, setType] = useState("ed25519");
  const [phrase, setPhrase] = useState("");
  const [text, setText] = useState("");
  const [certificate, setCertificate] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [pin, setPin] = useState(false);
  const now = useStore(here, (h) => h.now);
  const usb = mode === "make" && type.startsWith("usb");
  const go = async () => {
    setBusy(true);
    setError("");
    try {
      let value: Partial<SshKey>;
      if (usb) {
        const k = await makeUsbKey(type === "usb_ed25519", name.trim(), pin);
        if (!k) return setBusy(false);
        value = { label: name.trim() || "Security key", ...k };
      } else if (mode === "make") {
        const key_type = type.startsWith("rsa") ? { rsa: { bits: Number(type.slice(3)) } } : type;
        const k = await core.data<KeyInfo>("generate_key", { key_type, text: name || "key", passphrase: phrase || null });
        value = { label: name.trim() || types.find((t) => t[0] === type)![1].replace(/ \(.*|,.*/, ""), algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, passphrase: phrase || null };
      } else {
        const k = await core.data<KeyInfo>("inspect_key", { text, passphrase: phrase || null });
        value = { label: name.trim() || k.comment || k.algorithm, algorithm: k.algorithm, public_key: k.public_key, private_key: text.trim() + "\n", passphrase: phrase || null, certificate: certificate.trim() || null };
        if (certificate.trim()) await core.data("inspect_certificate", { text: certificate });
      }
      const id = await core.create("key", { storage: "vault", certificate: null, ...value });
      closeDialog();
      toast("Key saved", { kind: "ok" });
      then?.(id);
    } catch (e) {
      const locked = mode === "import" && (await core.data<boolean>("key_needs_passphrase", { text }).catch(() => false));
      setError(locked && !phrase ? "This key has a passphrase. Enter it below." : (e as Error).message);
    }
    setBusy(false);
  };
  return (
    <Dialog title="New key" onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={busy || (mode === "import" && !text.trim())}>{mode === "make" ? "Create" : "Import"}</Button></>}>
      <Segments label="How" value={mode} onChange={setMode} options={[{ value: "make", label: "Create" }, { value: "import", label: "Import" }]} />
      <Input label="Name" value={name} onChange={setName} placeholder="Laptop key" autoFocus />
      {mode === "make" ? <Select label="Kind" value={type} onChange={setType} options={now?.usb ? [...types, ...onUsb] : types} /> : (
        <>
          <TextArea label="Private key" mono rows={5} value={text} onChange={(t) => { setText(t); setError(""); }} error={error} placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" hint="OpenSSH, PEM or PuTTY (.ppk)" />
          <div><Button tight icon={FileKey} onClick={async () => { const [f] = await pick(); if (f) { setText(await f.text()); if (!name) setName(f.name); } }}>From a file</Button></div>
        </>
      )}
      {usb ? <>
        <Switch label="Ask for the PIN of the security key at every login" value={pin} onChange={setPin} />
        <p className="small soft">The key never leaves the security key; you touch it to log in. The server needs OpenSSH 8.2 or newer.</p>
        {error && <p className="small bad" role="alert">{error}</p>}
      </> : <Input label={mode === "make" ? "Passphrase, optional" : "Its passphrase, if it has one"} value={phrase} onChange={setPhrase} secret error={mode === "make" ? error : null} hint={mode === "make" ? "The vault is encrypted already. A passphrase protects the key if you export it." : undefined} />}
      {mode === "import" && <TextArea label="Certificate, optional" mono rows={2} value={certificate} onChange={setCertificate} placeholder="ssh-ed25519-cert-v01@openssh.com …" />}
    </Dialog>
  );
}
export function KeyDetails({ entry }: { entry: Entry<SshKey> }) {
  const k = entry.value;
  const [name, set] = useState(k.label);
  const [print, setPrint] = useState("");
  useState(() => void core.data<string>("fingerprint", { text: k.public_key }).then(setPrint, () => {}));
  const used = library.value.host.filter((h) => h.value.key_id === entry.id);
  const keep = async () => { if (name.trim() && name !== k.label) await attempt(core.update("key", entry.id, { label: name.trim() }, entry.vault)); closeDialog(); };
  return (
    <Dialog title={k.label} onClose={closeDialog} onSubmit={keep} foot={<><Button icon={Send} onClick={() => installKey(entry)}>Install on a server</Button><span className="grow" /><Button type="submit" kind="primary">Done</Button></>}>
      <Input label="Name" value={name} onChange={set} />
      <Fingerprint label={k.algorithm} text={print} />
      <div className="field"><span className="label">Public key</span><div className="with-button"><textarea readOnly className="input mono" rows={3} value={k.public_key} onFocus={(e) => e.target.select()} aria-label="Public key" /><IconButton label="Copy" icon={Copy} onClick={() => void copy(k.public_key, "Public key copied")} /></div><span className="hint">This half may be known to everyone. Servers list it in ~/.ssh/authorized_keys.</span></div>
      {k.certificate && <p className="note"><ShieldCheck size={16} aria-hidden />Has a certificate.</p>}
      <p className="small soft">{used.length ? `Used by ${used.map((h) => title(h.value)).join(", ")}.` : "No host uses it directly."}</p>
    </Dialog>
  );
}
function installKey(k: Entry<SshKey>) {
  openDialog(<HostPicker title={`Install “${k.value.label}” on`} action="Install" multiple done={async (ids) => {
    for (const h of ids) {
      const name = title(find("host", h)!.value);
      await core.task((id) => core.call("installKey", id, k.id, h)).then(() => toast(`${name} accepts this key now`, { kind: "ok" }), (e) => report(new Error(`${name}: ${e.message}`)));
    }
  }} />);
}
async function exportKey(k: Entry<SshKey>) {
  const yes = await confirm({ title: `Export “${k.value.label}”?`, text: k.value.has_passphrase ? "The file is protected by its passphrase." : "The file is not protected. Everyone who gets it can log in as you.", action: "Export", danger: !k.value.has_passphrase });
  if (!yes) return;
  const whole = await attempt(core.get("key", k.id));
  if (whole?.value.private_key) save(new Blob([whole.value.private_key]), k.value.label.replace(/[^\w.-]+/g, "_"));
}
export function IdentityDialog({ entry }: { entry: Entry<Identity> | null }) {
  const [v, set] = useState<Identity>(entry?.value ?? { label: "", username: "", password: null, key_id: null });
  const keys = useItems("key");
  const go = async () => {
    const value = { ...v, label: v.label.trim() || v.username };
    try {
      if (entry) await core.update("identity", entry.id, value, entry.vault);
      else await core.create("identity", value);
      closeDialog();
    } catch (e) {
      report(e);
    }
  };
  return (
    <Dialog title={entry ? "Edit login" : "New login"} onClose={closeDialog} onSubmit={go} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={!v.username.trim()}>Save</Button></>}>
      <Input label="Username" value={v.username} onChange={(username) => set({ ...v, username })} mono autoFocus />
      <Input label="Password" value={v.password ?? ""} onChange={(p) => set({ ...v, password: p || null })} secret />
      <Select label="Key" value={v.key_id ?? ""} onChange={(k) => set({ ...v, key_id: k || null })} options={[["", "None"], ...keys.map((k): [string, string] => [k.id, k.value.label])]} />
      <Input label="Name" value={v.label} onChange={(label) => set({ ...v, label })} placeholder={v.username || "Work account"} />
    </Dialog>
  );
}

export function Keys() {
  const [part, setPart] = useState<"keys" | "logins" | "known">("keys");
  const [query, setQuery] = useState("");
  const [keys, identities, known] = [useItems("key"), useItems("identity"), useItems("known_host")];
  const has = (t: string) => t.toLowerCase().includes(query.toLowerCase());
  const drop = async (what: string, id: string, vault: string, text: string) => { if (await confirm({ title: `Delete ${what}?`, text, action: "Delete", danger: true })) await attempt(core.remove(id, vault)); };
  const users = (id: string) => library.value.host.filter((h) => h.value.key_id === id || h.value.identity_id === id).length;
  const usedText = (id: string) => (users(id) ? `${count(users(id), "host")} will ask how to log in.` : "This cannot be undone.");
  return (
    <div className="page">
      <Header name="Keys and logins">
        <SearchField value={query} onChange={setQuery} placeholder="Search" />
        {part === "keys" && <Button kind="primary" icon={Plus} onClick={() => newKey()}>New key</Button>}
        {part === "logins" && <Button kind="primary" icon={Plus} onClick={() => openDialog(<IdentityDialog entry={null} />)}>New login</Button>}
      </Header>
      <div className="filters"><Segments label="Show" value={part} onChange={setPart} options={[{ value: "keys", label: `Keys (${keys.length})` }, { value: "logins", label: `Logins (${identities.length})` }, { value: "known", label: `Known servers (${known.length})` }]} /></div>
      {part === "keys" && (!keys.length ? <Empty icon={KeyRound} title="Log in without passwords" action={<Button kind="primary" icon={Plus} onClick={() => newKey()}>New key</Button>}>A key is safer than a password. Create one here, or import those you have, and install it on your servers with one click.</Empty> : (
        <ul className="cards grid broad">{keys.filter((k) => has(k.value.label + k.value.algorithm)).map((k) => (
          <li key={k.id} className="item">
            <span className="badge key"><KeyRound size={18} aria-hidden /></span>
            <button type="button" className="grow" onClick={() => openDialog(<KeyDetails entry={k} />)}><div className="row"><span className="cut">{k.value.label}</span>{k.value.certificate && <span className="chip info">Certificate</span>}{k.value.storage !== "vault" && <span className="chip warn">{k.value.storage === "security_key" ? "Security key" : "On another device"}</span>}</div><div className="cut mono sub">{k.value.algorithm}</div></button>
            <span className="small faint num">{users(k.id) ? count(users(k.id), "host") : ""}</span>
            <IconButton label={`More for ${k.value.label}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
              { label: "Copy public key", icon: Copy, action: () => void copy(k.value.public_key, "Public key copied") },
              { label: "Install on servers", icon: Send, action: () => installKey(k) },
              { label: "Export", icon: Download, disabled: !k.value.has_private, action: () => void exportKey(k) },
              null,
              { label: "Delete", icon: Trash2, danger: true, action: () => void drop(`the key “${k.value.label}”`, k.id, k.vault, usedText(k.id)) },
            ]))} />
          </li>
        ))}</ul>
      ))}
      {part === "logins" && (!identities.length ? <Empty icon={UserRound} title="One login for many servers" action={<Button kind="primary" icon={Plus} onClick={() => openDialog(<IdentityDialog entry={null} />)}>New login</Button>}>Save a username with its password or key once and use it for all hosts it belongs to. Change it in one place.</Empty> : (
        <ul className="cards grid broad">{identities.filter((i) => has(i.value.label + i.value.username)).map((i) => (
          <li key={i.id} className="item">
            <span className="badge login"><UserRound size={18} aria-hidden /></span>
            <button type="button" className="grow" onClick={() => openDialog(<IdentityDialog entry={i} />)}><div className="cut">{i.value.label}</div><div className="cut mono sub">{i.value.username}</div></button>
            {i.value.password && <span className="chip">Password</span>}{i.value.key_id && <span className="chip">{find("key", i.value.key_id)?.value.label ?? "Key"}</span>}
            <span className="small faint num">{users(i.id) ? count(users(i.id), "host") : ""}</span>
            <IconButton label="Edit" icon={Pencil} onClick={() => openDialog(<IdentityDialog entry={i} />)} />
            <IconButton label="Delete" icon={Trash2} onClick={() => void drop(`the login “${i.value.label}”`, i.id, i.vault, usedText(i.id))} />
          </li>
        ))}</ul>
      ))}
      {part === "known" && (!known.length ? <Empty icon={ShieldCheck} title="No servers yet">When you connect to a server for the first time and trust it, its identity is kept here and checked every time after that.</Empty> : (
        <ul className="list rows">{known.filter((k) => has(k.value.address)).map((k) => (
          <li key={k.id} className="item"><span className="grow"><div className="cut mono">{k.value.address}</div><div className="cut mono sub">{k.value.algorithm} {k.value.fingerprint}</div></span><IconButton label={`Forget ${k.value.address}`} icon={Trash2} onClick={() => void drop(`what is known about ${k.value.address}`, k.id, k.vault, "You are asked again whether to trust this server when you connect next.")} /></li>
        ))}</ul>
      ))}
    </div>
  );
}

