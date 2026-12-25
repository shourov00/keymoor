import { Fingerprint, KeyRound, ShieldCheck, TriangleAlert } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { arrive, signIn } from "../core/hub";
import { product } from "../product";
import { Button, Input, Select, Spinner } from "../ui";
import { Mark, Overlays, Shell } from "./App";
import { attempt, confirm, core, vault } from "./core";
import { useStore } from "./store";

function Card({ title, children, onSubmit }: { title: string; children: ReactNode; onSubmit?: () => void }) {
  return (
    <div className="gate">
      <form onSubmit={(e) => { e.preventDefault(); onSubmit?.(); }}>
        <Mark size={40} />
        <h1>{title}</h1>
        {children}
      </form>
    </div>
  );
}
function SignIn({ done }: { done: () => void }) {
  const [key, set] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    await signIn(key).then(done, (e) => setError(e.kind === "forbidden" ? "This key is not right." : e.message));
    setBusy(false);
  };
  return (
    <Card title={`Sign in this ${product.here}`} onSubmit={go}>
      <p className="soft">The hub printed an address with a key when it started. Open that address once in this {product.here}, or paste the key here.</p>
      <Input label="Key or address" value={key} onChange={(v) => { set(v); setError(""); }} secret error={error} autoFocus />
      <Button type="submit" kind="primary" disabled={!key || busy} icon={KeyRound}>Sign in</Button>
    </Card>
  );
}
export const lockChoices: [string, string][] = [["5", "After 5 minutes"], ["15", "After 15 minutes"], ["60", "After 1 hour"], ["480", "After 8 hours"], ["1440", "After a day"], ["0", "Never"]];

function Welcome() {
  const [password, set] = useState("");
  const [again, setAgain] = useState("");
  const [lock, setLock] = useState("60");
  const [busy, setBusy] = useState(false);
  const make = async (p: string | null) => {
    setBusy(true);
    await attempt(core.call("create", p, p ? Number(lock) : 0));
    void navigator.storage?.persist?.();
    setBusy(false);
  };
  const short = password.length < 8;
  return (
    <Card title={`Welcome to ${product.name}`} onSubmit={() => !short && password === again && make(password)}>
      <p className="soft">Your servers, keys and passwords are kept in a vault that is encrypted in this {product.here}. Choose a password for it. Nobody can reset it for you.</p>
      <Input label="Vault password" value={password} onChange={set} secret autoFocus error={password && short ? "At least 8 characters" : null} />
      <Input label="Repeat it" value={again} onChange={setAgain} secret error={again && again !== password ? "The two are different" : null} />
      <Select label="Lock when not used" value={lock} onChange={setLock} options={lockChoices} />
      <Button type="submit" kind="primary" disabled={short || again !== password || busy} icon={ShieldCheck}>Create vault</Button>
      <Button kind="quiet" disabled={busy} onClick={() => make(null)}>Continue without a password</Button>
      <p className="small faint">Without a password, everyone who can use this {product.here} can use your servers.</p>
    </Card>
  );
}
function Unlock() {
  const [password, set] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    await core.call("unlock", password).catch((e) => (setError(e.message), set("")));
    setBusy(false);
  };
  const forget = async () => {
    if (await confirm({ title: "Start over?", text: `This deletes the vault of this ${product.here} with all its hosts, keys and passwords. Only do this if the password is lost.`, action: "Delete the vault", danger: true })) await attempt(core.call("erase"));
  };
  return (
    <Card title="Vault locked" onSubmit={go}>
      <Input label="Vault password" value={password} onChange={(v) => { set(v); setError(""); }} secret autoFocus error={error} autoComplete="current-password" />
      <Button type="submit" kind="primary" disabled={!password || busy} icon={Fingerprint}>Unlock</Button>
      <Button kind="quiet" onClick={forget}>Password forgotten</Button>
    </Card>
  );
}

export function Gate() {
  const [hub, setHub] = useState<"in" | "out" | "offline" | null>(null);
  const { status, crashed, ready } = useStore(vault, (v) => v);
  useEffect(() => void arrive().then(setHub), []);
  const inside = () => {
    if (hub === null) return <div className="gate"><Spinner label="Starting" /></div>;
    if (hub === "out") return <SignIn done={() => setHub("in")} />;
    if (crashed || status.state === "broken")
      return (
        <Card title="Something went wrong" onSubmit={() => location.reload()}>
          <TriangleAlert className="bad" />
          <p className="soft">The app had to stop. What you saved is still there.</p>
          <code className="mono small faint">{crashed ?? status.problem}</code>
          <Button type="submit" kind="primary">Start again</Button>
        </Card>
      );
    if (status.state === "busy") return <Card title="Open in another tab"><p className="soft">This {product.here} can only use the vault in one tab at a time. Close the other one and this tab continues by itself.</p></Card>;
    if (status.state === "new") return <Welcome />;
    if (status.state === "locked") return <Unlock />;
    return ready ? <Shell /> : <div className="gate"><Spinner label="Opening the vault" /></div>;
  };
  return <>{inside()}<Overlays /></>;
}
