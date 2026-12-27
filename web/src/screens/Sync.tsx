import { Check, Copy, Download, ExternalLink, Globe, KeyRound, Laptop, LifeBuoy, LogOut, MonitorSmartphone, RefreshCw, Smartphone, Tablet, TextCursorInput, Trash2, UserPlus } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import rulesText from "../../../services/firebase/firestore.rules?raw";
import { ago, attempt, closeDialog, confirm, copy, core, openDialog, save, sync, toast } from "../app/core";
import { prepareGoogle, signInWithGoogle } from "../app/google";
import { useStore } from "../app/store";
import { browserName, hub } from "../core/hub";
import type { KeyHolder, SyncStatus } from "../core/types";
import { firebase, isShared, product } from "../product";
import { Button, Dialog, Input, Segments, Spinner, Switch, TextArea } from "../ui";
import { GoogleButton } from "../ui/google";

const op = <T = null,>(name: string, args: object = {}) => core.call<T>("sync", name, args);
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const Out = ({ href, children }: { href: string; children: ReactNode }) => <a href={href} target="_blank" rel="noreferrer">{children} <ExternalLink size={13} aria-hidden /></a>;

type Step = "loading" | "project" | "sign-in" | "rules" | "key" | "join" | "done";
const allSteps: [Step, string][] = [["project", "Project"], ["sign-in", "Sign in"], ["rules", "Database"], ["key", "Key"]];

function Steps({ at, shared }: { at: Step; shared: boolean }) {
  const names = shared ? allSteps.filter(([s]) => s === "sign-in" || s === "key") : allSteps;
  const now = names.findIndex(([s]) => s === (at === "join" ? "key" : at));
  return <ol className="wizard" aria-label="Steps">{names.map(([s, name], i) => <li key={s} aria-current={i === now ? "step" : undefined} className={i < now ? "past" : ""}><span className="tick num">{i < now ? <Check size={13} aria-hidden /> : i + 1}</span>{name}</li>)}</ol>;
}

/** The project to sync through, if anybody named one: this browser, another one through the hub, or this build. */
async function findProject() {
  const given = (await hub<object | null>("firebase").catch(() => null)) ?? firebase;
  const project = sync.value.project ?? (given && (await op<SyncStatus["project"]>("project", { text: JSON.stringify(given) }).catch(() => null)));
  return { project, known: !!given };
}
const enter = async (project: NonNullable<SyncStatus["project"]>) => {
  const a = await signInWithGoogle(project);
  await op("resume", { uid: a.uid, email: a.email, token: a.token });
};

const SharedHint = () => <p className="small faint">Your vault is encrypted in this {product.here} first and then kept in {product.name}’s Google Firebase database. Nobody else can open it, neither {product.name} nor Google. They do see your email address, when you sync, how much, and the names of your devices. You can delete all of it at any time.</p>;

function Offer({ problem }: { problem?: string | null }) {
  const [busy, setBusy] = useState(false);
  // Found ahead, because browsers only open a window right after a click.
  const [found] = useState(findProject);
  const named = useStore(sync, (s) => s.project);
  const shared = isShared((named ?? firebase)?.project_id);
  useEffect(prepareGoogle, []);
  const go = async () => {
    const project = sync.value.project ?? (await found).project;
    if (!project) return openDialog(<SyncSetup />);
    setBusy(true);
    await enter(project).then(() => openDialog(<SyncSetup />), (e) => e.kind !== "cancelled" && openDialog(<SyncSetup problem={cap(e.message)} />));
    setBusy(false);
  };
  return (
    <div className="offer">
      <span className="kinds" aria-hidden>{[Laptop, Tablet, Smartphone, Globe].map((Icon, i) => <Icon key={i} size={22} strokeWidth={1.5} />)}</span>
      <div className="col"><h3>Your servers on all your devices</h3><p className="soft">Hosts, keys and snippets follow you to every phone, computer and browser. They are encrypted in this {product.here} first, so Google cannot read them.</p></div>
      <GoogleButton disabled={busy} onClick={() => void go()} />
      {shared && <><SharedHint /><div><Button tight onClick={() => openDialog(<SyncSetup own />)}>Use my own Firebase project</Button></div></>}
      {problem && <p className="bad small">{cap(problem)}.</p>}
    </div>
  );
}

/** They can be large, and everybody shares the space. */
async function leaveOutLogs() {
  const v = (await core.data<{ id: string; sync_credentials: boolean; sync_logs: boolean }[]>("vaults")).find((v) => v.id === "personal");
  if (v?.sync_logs) await op("contents", { credentials: v.sync_credentials, logs: false });
}

export function SyncSetup({ problem = "", own = false }: { problem?: string; own?: boolean }) {
  const s = useStore(sync, (s) => s);
  const [step, go] = useState<Step>("loading");
  const [config, setConfig] = useState("");
  const [error, setError] = useState(problem);
  const [busy, setBusy] = useState(false);
  const [recovery, setRecovery] = useState("");
  const [kept, setKept] = useState(false);
  const [known, setKnown] = useState(false);
  useEffect(() => {
    prepareGoogle();
    void (async () => {
      const { project, known } = await findProject();
      setKnown(known);
      if (own) go("project");
      else if (project && sync.value.uid) await run(begin);
      else go(project ? "sign-in" : "project");
    })();
  }, []);
  useEffect(() => { if (step === "join" && s.phase === "ready") go("done"); }, [step, s.phase]);
  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    await work().catch((e) => e.kind !== "cancelled" && setError(cap(e.message)));
    setBusy(false);
  };
  const shared = isShared(s.project?.project_id);
  const setProject = () => run(async () => {
    const p = await op<object>("project", { text: config });
    await hub("firebase", { method: "PUT", body: p });
    go("sign-in");
  });
  const useBuiltIn = () => run(async () => {
    const p = await op<object>("project", { text: JSON.stringify(firebase) });
    await hub("firebase", { method: "PUT", body: p });
    go("sign-in");
  });
  const begin = async () => {
    try {
      if (isShared(sync.value.project?.project_id)) await leaveOutLogs();
      const r = await op<{ state: string; recovery_key: string | null }>("start", { device: browserName() });
      setRecovery(r.recovery_key ?? "");
      go(r.state === "locked" ? "join" : r.recovery_key ? "key" : "done");
    } catch (e) {
      go(isShared(sync.value.project?.project_id) ? "sign-in" : "rules");
      throw e;
    }
  };
  const signIn = () => run(async () => {
    await enter(sync.value.project!);
    await begin();
  });
  const rules = rulesText.replace("YOUR-ACCOUNT-ID", s.uid);
  const console_ = `https://console.firebase.google.com/project/${s.project?.project_id ?? "_"}`;
  const close = async () => {
    if (step === "key" && !kept && !(await confirm({ title: "Close without keeping the key?", text: "It is not shown again. You can make a new one in the settings.", action: "Close" }))) return;
    closeDialog();
  };
  const next: Partial<Record<Step, ReactNode>> = {
    project: <>{firebase && <Button disabled={busy} onClick={useBuiltIn}>{isShared(firebase.project_id) ? `Use ${product.name}’s storage` : `Use ${firebase.project_id}`}</Button>}<Button kind="primary" disabled={!config.trim() || busy} onClick={setProject}>Continue</Button></>,
    "sign-in": <><Button onClick={() => (setError(""), go("project"))}>{shared ? "Use my own Firebase project" : "Another project"}</Button><GoogleButton disabled={busy} onClick={signIn} /></>,
    rules: <Button kind="primary" disabled={busy} onClick={() => run(begin)}>Start syncing</Button>,
    key: <Button kind="primary" disabled={!kept} onClick={closeDialog}>Done</Button>,
    done: <Button kind="primary" onClick={closeDialog}>Done</Button>,
  };
  return (
    <Dialog title="Sync your devices" wide onClose={() => void close()} foot={next[step] && <>{busy && <Spinner />}<span className="grow" />{next[step]}</>}>
      {step !== "done" && step !== "loading" && <Steps at={step} shared={shared && step !== "project"} />}
      {step === "loading" && <Spinner label="Looking" />}
      {step === "project" && <>
        <p className="soft">Your vault is kept in a Firebase project of your own. The free plan is enough. Everything is encrypted in this {product.here} first, so Google cannot read your hosts, passwords or keys.</p>
        <p className="small faint">Google does see your account, when you sync, how much, how many entries there are, and the names of your devices.</p>
        <ol className="how">
          <li>Open the <Out href="https://console.firebase.google.com/">Firebase console</Out> and create a project. You do not need Google Analytics.</li>
          <li>In the project settings, add a web app. Any name will do.</li>
          <li>Copy the <code className="mono">firebaseConfig</code> it shows, and paste it here.</li>
        </ol>
        <TextArea label="Configuration" value={config} onChange={(v) => { setConfig(v); setError(""); }} mono rows={6} placeholder={'const firebaseConfig = {\n  apiKey: "…",\n  projectId: "…",\n};'} error={error} />
      </>}
      {step === "sign-in" && <>
        <p className="soft">Sign in with the Google account that your vault should belong to. Use the same one on all your devices.</p>
        {shared ? <SharedHint /> : !known || error ? <ol className="how">
          <li>In the <Out href={`${console_}/authentication/providers`}>console</Out>, open Authentication, Sign-in method, and switch on Google.</li>
          <li>Under Settings, Authorized domains, add <button type="button" className="link mono" onClick={() => void copy(location.hostname)}>{location.hostname}</button>.</li>
        </ol> : <p className="small faint">Project {s.project?.project_id}</p>}
        {error && <p className="bad small" role="alert">{error}</p>}
      </>}
      {step === "rules" && <>
        {error && <p className="bad small" role="alert">{error}</p>}
        <p className="soft">You are signed in as {s.email || s.uid}, but the database of this project is not ready for that account. This is needed once, not on every device.</p>
        <ol className="how">
          <li>In the <Out href={`${console_}/firestore`}>console</Out>, open Firestore Database and create one in production mode, in a region near you.</li>
          <li>Under Rules, replace everything with this text and publish it.</li>
        </ol>
        <pre className="code mono small">{rules}</pre>
        <div><Button icon={Copy} onClick={() => void copy(rules, "Rules copied")}>Copy rules</Button></div>
      </>}
      {step === "key" && <RecoveryKey text={recovery} kept={kept} setKept={setKept} />}
      {step === "join" && <Join />}
      {step === "done" && <Joined />}
    </Dialog>
  );
}
const Joined = () => <div className="col" style={{ alignItems: "center", padding: "20px 0" }}><span className="tick on" style={{ width: 40, height: 40 }}><Check size={22} aria-hidden /></span><h3>This {product.here} is synced</h3><p className="soft">{isShared(sync.value.project?.project_id) ? "Changes appear on your other devices when you open them, or within two minutes." : "Changes appear on your other devices within seconds."}</p></div>;

function RecoveryKey({ text, kept, setKept }: { text: string; kept: boolean; setKept: (v: boolean) => void }) {
  return (
    <>
      <p className="soft">This key opens your vault on a new device when no other device is at hand. Keep it outside this computer, in a password manager or on paper. If you lose it and all your devices, nobody can get your data back.</p>
      <code className="code mono recoverykey" aria-label="Recovery key">{text}</code>
      <div className="row wrap"><Button icon={Copy} onClick={() => void copy(text, "Recovery key copied")}>Copy</Button><Button icon={Download} onClick={() => save(new Blob([`${product.name} recovery key\n\n${text}\n`], { type: "text/plain" }), `${product.name}-recovery-key.txt`)}>Save as file</Button></div>
      <Switch label="I have stored the key in a safe place" value={kept} onChange={setKept} />
    </>
  );
}
function RecoveryDialog({ text }: { text: string }) {
  const [kept, set] = useState(false);
  return <Dialog title="Your new recovery key" onClose={closeDialog} foot={<Button kind="primary" disabled={!kept} onClick={closeDialog}>Done</Button>}><RecoveryKey text={text} kept={kept} setKept={set} /></Dialog>;
}

function Join() {
  const [way, setWay] = useState<"device" | "key" | "phrase">("device");
  const [code, setCode] = useState("");
  const [text, set] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (work: Promise<unknown>) => {
    setBusy(true);
    setError("");
    await work.catch((e) => setError(cap(e.message)));
    setBusy(false);
  };
  const open = () => run(op(way === "key" ? "unlock" : "unlock_passphrase", { text, device: browserName() }));
  return (
    <form className="col" style={{ gap: 14 }} onSubmit={(e) => { e.preventDefault(); void open(); }}>
      <p className="soft">Your vault is already in use on another device. This {product.here} needs its key.</p>
      <Segments label="How to open it" value={way} onChange={(v) => { setWay(v); set(""); setError(""); }} options={[{ value: "device", label: "Another device" }, { value: "key", label: "Recovery key" }, { value: "phrase", label: "Passphrase" }]} />
      {way === "device" ? (code ? <>
        <div className="code paircode mono" aria-label="Code">{code}</div>
        <p className="soft">On a device that is already in, open {product.name}. It says that this {product.here} wants to join. Type the code there.</p>
        <p className="row small faint"><Spinner label="Waiting" /> Waiting for the other device</p>
      </> : <div><Button kind="primary" icon={UserPlus} disabled={busy} onClick={() => run(op<string>("ask", { device: browserName() }).then(setCode))}>Ask my other devices</Button></div>) : <>
        <Input label={way === "key" ? "Recovery key" : "Passphrase"} value={text} onChange={(v) => { set(v); setError(""); }} mono={way === "key"} secret={way === "phrase"} hint={way === "phrase" ? "If you set one in the settings of another device" : undefined} />
        <div><Button type="submit" kind="primary" icon={KeyRound} disabled={!text.trim() || busy}>Open the vault</Button></div>
      </>}
      {error && <p className="bad small" role="alert">{error}</p>}
    </form>
  );
}

export function Knock() {
  const waiting = useStore(sync, (s) => s.waiting);
  const [refused, setRefused] = useState<string[]>([]);
  const w = waiting.find((w) => !refused.includes(w.id + w.at));
  const [code, set] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => { set(""); setError(""); }, [w?.id]);
  if (!w) return null;
  const answer = async (code: string | null) => {
    setBusy(true);
    await op("answer", { id: w.id, code }).then(() => code && toast(`${w.label} can open your vault now`, { kind: "ok" }), (e) => setError(cap(e.message)));
    setBusy(false);
  };
  return (
    <Dialog title="A new device wants to join" onClose={() => setRefused((r) => [...r, w.id + w.at])} onSubmit={() => code.trim() && void answer(code)}
      foot={<><Button disabled={busy} onClick={() => void answer(null)}>Refuse</Button><Button type="submit" kind="primary" disabled={busy || !code.trim()}>Let it in</Button></>}>
      <p className="soft"><strong>{w.label}</strong> signed in to your account {ago(w.at)} and asks for the key of your vault, with all servers and passwords in it. Refuse if this was not you.</p>
      <Input label="Code shown on the new device" value={code} onChange={(v) => { set(v); setError(""); }} mono error={error} autoFocus />
    </Dialog>
  );
}

function PassphraseDialog() {
  const [text, set] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  const short = text.length < 12;
  const go = async () => {
    setBusy(true);
    if ((await attempt(op("set_passphrase", { text }))) !== undefined) (closeDialog(), toast("Passphrase set", { kind: "ok" }));
    setBusy(false);
  };
  return (
    <Dialog title="Set a sync passphrase" onClose={closeDialog} onSubmit={() => !short && text === again && void go()} foot={<><Button onClick={closeDialog}>Cancel</Button><Button type="submit" kind="primary" disabled={short || text !== again || busy}>Save</Button></>}>
      <p className="soft">It opens your vault on a new device, like the recovery key. Choose something long that you use nowhere else.</p>
      <Input label="Passphrase" value={text} onChange={set} secret autoFocus error={text && short ? "At least 12 characters" : null} />
      <Input label="Repeat it" value={again} onChange={setAgain} secret error={again && again !== text ? "The two are different" : null} />
    </Dialog>
  );
}
const icons = { keychain: KeyRound, recovery_key: LifeBuoy, passphrase: TextCursorInput, device: MonitorSmartphone, member: MonitorSmartphone };
function Holders() {
  const last = useStore(sync, (s) => s.last);
  const [list, set] = useState<KeyHolder[]>([]);
  const load = () => void op<KeyHolder[]>("holders").then((l) => set((old) => (JSON.stringify(old) === JSON.stringify(l) ? old : l)), () => {});
  useEffect(load, [last]);
  const shut = async (h: KeyHolder) => {
    if (await confirm({ title: `Shut out “${h.label}”?`, text: "It gets nothing new from now on. What it already has, it may keep. If a device was lost, also change the passwords and keys that were on it.", action: "Shut out", danger: true })) await attempt(op("revoke", { id: h.id }).then(load));
  };
  return <ul className="list">{list.map((h) => {
    const Icon = icons[h.kind];
    return <li key={h.id} className="item" style={{ padding: "6px 0" }}><Icon size={18} className="faint" aria-hidden /><span className="grow cut">{h.label} {h.is_this_device && <span className="chip accent">This {product.here}</span>}</span>{!h.is_this_device && h.kind !== "recovery_key" && <Button tight onClick={() => void shut(h)}>Shut out</Button>}</li>;
  })}</ul>;
}

export function SyncSettings() {
  const s = useStore(sync, (s) => s);
  const [what, setWhat] = useState<{ sync_credentials: boolean; sync_logs: boolean } | null>(null);
  useEffect(() => void core.data<{ id: string; sync_credentials: boolean; sync_logs: boolean }[]>("vaults").then((v) => setWhat(v.find((v) => v.id === "personal") ?? null)), [s.last]);
  const contents = (c: Partial<NonNullable<typeof what>>) => {
    const next = { ...what!, ...c };
    setWhat(next);
    void attempt(op("contents", { credentials: next.sync_credentials, logs: next.sync_logs }));
  };
  if (s.phase === "off") return <Offer problem={s.problem} />;
  const shared = isShared(s.project?.project_id);
  const place = shared ? `${product.name}’s storage` : "Firebase";
  const phases: Record<SyncStatus["phase"], [string, string]> = {
    off: ["", ""], working: ["busy", "Syncing"], ready: ["ok", `Up to date, checked ${s.last ? ago(s.last) : "just now"}`], offline: ["warn", "Google cannot be reached. Changes are sent later."],
    locked: ["warn", "Waiting for the key"], signed_out: ["bad", "Your Google sign-in has ended"], failed: ["bad", cap(s.problem ?? "Something went wrong")],
  };
  const signOut = async () => {
    if (await confirm({ title: "Stop syncing here?", text: `Your vault stays in this ${product.here} and in ${place}. To sync again, sign in again.`, action: "Stop syncing" })) await attempt(op("sign_out"));
  };
  const again = () => attempt(enter(s.project!));
  const erase = async () => {
    if (!shared) {
      if (await confirm({ title: "Delete your vault from Firebase?", text: "Syncing stops on all your devices. What is stored on each device stays there.", action: "Delete from Firebase", danger: true })) await attempt(op("erase").then(() => toast("Deleted from Firebase", { kind: "ok" })));
      return;
    }
    if (!(await confirm({ title: "Delete your account?", text: `This deletes your vault, your list of devices and your account from ${place}. Syncing stops on all your devices. What is stored on each device stays there. Sign in with Google once more to confirm.`, action: "Sign in and delete", danger: true }))) return;
    await attempt((async () => {
      const a = await signInWithGoogle(s.project!);
      if (a.uid !== s.uid) throw new Error(`That is another account. Choose ${s.email}.`);
      await op("resume", { uid: a.uid, email: a.email, token: a.token });
      await op("delete_account");
      toast("Your account and everything in it are deleted", { kind: "ok" });
    })());
  };
  return (
    <>
      <div className="row"><span className={"dot " + phases[s.phase][0]} /><span className="grow"><div>{phases[s.phase][1]}</div><div className="sub">{s.email || s.uid} · {shared ? place : s.project?.project_id}</div></span>
        {s.phase === "signed_out" ? <GoogleButton onMouseEnter={prepareGoogle} onClick={() => void again()}>Sign in again</GoogleButton> : <Button icon={RefreshCw} onClick={() => void attempt(core.call("syncNow"))}>Sync now</Button>}</div>
      {s.phase === "locked" ? <Join /> : <>
        {what && <><Switch label="Passwords and private keys too" value={what.sync_credentials} onChange={(v) => contents({ sync_credentials: v })} />{(!shared || what.sync_logs) && <Switch label="Session logs too" hint="They can be large. The free plan of Firebase holds 1 GB." value={what.sync_logs} onChange={(v) => contents({ sync_logs: v })} />}</>}
        <div><h3 className="label">Who can open it</h3><Holders /></div>
        <div className="row wrap">
          <Button icon={LifeBuoy} onClick={async () => { const k = await attempt(op<string>("recovery_key")); if (k) openDialog(<RecoveryDialog text={k} />); }}>New recovery key</Button>
          <Button icon={TextCursorInput} onClick={() => openDialog(<PassphraseDialog />)}>Set a passphrase</Button>
        </div>
      </>}
      <div className="row wrap"><Button icon={LogOut} onClick={() => void signOut()}>Stop syncing</Button><Button icon={Trash2} kind="danger" onClick={() => void erase()}>{shared ? "Delete my account" : "Delete from Firebase"}</Button></div>
    </>
  );
}
