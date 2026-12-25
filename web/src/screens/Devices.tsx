import { product } from "../product";
import { CircleArrowLeft, CircleArrowRight, ExternalLink, Globe, Laptop, LogOut, ShieldAlert, ShieldCheck, Smartphone, Tablet, Trash2 } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { ago, attempt, closeDialog, core, openDialog, sync, toast, vault } from "../app/core";
import { useStore } from "../app/store";
import type { FirebaseSession } from "../core/types";
import { Button, Dialog, Spinner, Switch } from "../ui";

const UNUSED = 90 * 86_400;
const now = () => Date.now() / 1000;
const when = (t: number) => new Date(t * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
const active = (s: FirebaseSession) => (s.is_this_device || now() - s.seen < 20 * 60 ? "Active now" : `Active ${ago(s.seen)}`);
const icon = (s: FirebaseSession) => (/^macOS/.test(s.about.system) ? Laptop : /^iPadOS/.test(s.about.system) ? Tablet : /^iOS/.test(s.about.system) ? Smartphone : Globe);

function EndDialog({ list, done }: { list: FirebaseSession[]; done: () => void }) {
  const [erase, setErase] = useState(false);
  const [busy, setBusy] = useState(false);
  const what = list.length === 1 ? `“${list[0]!.about.label}”` : `${list.length} devices`;
  const go = async () => {
    setBusy(true);
    const r = await attempt(core.call("sync", "end_sessions", { ids: list.map((s) => s.id), erase }).then(() => true));
    setBusy(false);
    if (r) (closeDialog(), toast(list.length === 1 ? `${list[0]!.about.label} is signed out` : `${what} are signed out`, { kind: "ok" }), done());
  };
  return (
    <Dialog title={`Sign out ${what}?`} onClose={closeDialog} onSubmit={() => void go()} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="danger" disabled={busy}>{erase ? "Sign out and erase" : "Sign out"}</Button></>}>
      <p className="soft">It gets nothing new, and needs a code or the recovery key to come back. If a device was lost, also change the passwords and keys that were on it.</p>
      <Switch label="Erase the vault there too" hint="Happens the next time the app is open there with a connection, and cannot be undone there." value={erase} onChange={setErase} />
    </Dialog>
  );
}
function Point({ good, yes, no, children }: { good: boolean; yes: string; no: string; children?: ReactNode }) {
  const Icon = good ? ShieldCheck : ShieldAlert;
  return <li className="item" style={{ padding: "6px 0" }}><Icon size={18} style={{ color: good ? "var(--ok)" : "var(--warn)" }} aria-hidden /><span className="grow">{good ? yes : no}</span>{!good && children}</li>;
}

export function Devices() {
  const phase = useStore(sync, (s) => s.phase);
  const { status } = useStore(vault, (v) => v);
  const [list, set] = useState<FirebaseSession[] | null>(null);
  const [problem, setProblem] = useState("");
  const [all, setAll] = useState(false);
  const off = phase === "off" || phase === "signed_out";
  const load = () => void core.call<FirebaseSession[]>("sync", "sessions", {}).then((l) => (set(l), setProblem("")), (e) => setProblem(e.message));
  useEffect(() => {
    set(null);
    if (off) return;
    load();
    const t = setInterval(load, 30_000);
    return () => clearInterval(t);
  }, [off]);
  if (off) return <p className="soft">Sign in with Google to see your devices here.</p>;
  if (!list) return problem ? <p className="soft">{problem.charAt(0).toUpperCase() + problem.slice(1)}</p> : <Spinner label="Looking" />;
  const open = list.filter((s) => !s.ended);
  const others = open.filter((s) => !s.is_this_device);
  const old = others.filter((s) => now() - s.seen > UNUSED);
  const end = (l: FirebaseSession[]) => openDialog(<EndDialog list={l} done={load} />);
  const events = list
    .flatMap((s) => {
      const name = s.about.label;
      const began = { id: s.id + "+", at: s.began, text: `${name} signed in`, Icon: CircleArrowRight };
      if (!s.ended) return [began];
      const how = (s.ended_by ? `${s.ended_by} signed ${name} out` : `${name} signed out`) + (s.erased ? ", and it was erased" : s.erase ? ", to be erased when it is next online" : "");
      return [began, { id: s.id + "-", at: s.ended, text: how, Icon: s.erase ? Trash2 : CircleArrowLeft }];
    })
    .sort((a, b) => b.at - a.at);
  return (
    <>
      <ul className="list" aria-label="Signed in">{open.map((s) => {
        const Icon = icon(s);
        return (
          <li key={s.id} className="item" style={{ padding: "6px 0" }}>
            <Icon size={18} className="faint" aria-hidden />
            <span className="grow">
              <div className="cut">{s.about.label} {s.is_this_device && <span className="chip accent">This {product.here}</span>}</div>
              <div className="sub num">{[s.about.system, s.about.app && `version ${s.about.app}`, active(s)].filter(Boolean).join(" · ")}</div>
              <div className="sub num">Signed in {when(s.began)}{!s.opens_vault && ", cannot open the vault"}</div>
            </span>
            {!s.is_this_device && <Button tight icon={LogOut} aria-label={`Sign out ${s.about.label}`} onClick={() => end([s])}>Sign out</Button>}
          </li>
        );
      })}</ul>
      {others.length > 0 && <div><Button icon={LogOut} kind="danger" onClick={() => end(others)}>Sign out everywhere else</Button></div>}
      <div><h3 className="label">Security check</h3><ul className="list">
        <Point good={status.password} yes={`The vault has a password in this ${product.here}`} no={`No password: anybody who uses this ${product.here} can open the vault. Set one under Vault.`} />
        <Point good={!old.length} yes="No device is signed in without being used" no={`${old.map((s) => s.about.label).join(", ")}: not used for three months`}><Button tight onClick={() => end(old)}>Sign out</Button></Point>
      </ul>
        <p className="small"><a href="https://myaccount.google.com/device-activity" target="_blank" rel="noreferrer">Where your Google account is signed in <ExternalLink size={13} aria-hidden /></a> · <a href="https://myaccount.google.com/security-checkup" target="_blank" rel="noreferrer">Its security check <ExternalLink size={13} aria-hidden /></a></p></div>
      <div><h3 className="label">Activity</h3><ul className="list" aria-label="Activity">{(all ? events : events.slice(0, 8)).map((e) => <li key={e.id} className="item" style={{ padding: "6px 0" }}><e.Icon size={18} className="faint" aria-hidden /><span className="grow">{e.text}</span><span className="sub num">{when(e.at)}</span></li>)}</ul>
        {events.length > 8 && !all && <Button tight onClick={() => setAll(true)}>Show all</Button>}</div>
    </>
  );
}
