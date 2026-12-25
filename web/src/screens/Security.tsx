import { product } from "../product";
import { ChevronRight, ShieldAlert, ShieldCheck } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { attempt, core, count, find, library, openDialog } from "../app/core";
import { go } from "../app/sessions";
import { useStore } from "../app/store";
import type { LeakReport, Risk, RiskItem, RiskKind } from "../core/types";
import { Button } from "../ui";
import { editGroup, editHost } from "./HostEditor";
import { IdentityDialog, KeyDetails } from "./Keys";

const words: Record<RiskKind, { title: string; advice: string; serious?: boolean }> = {
  telnet: { title: "Connections without encryption", advice: "Telnet sends everything in the clear, the password too. Use SSH if the server has it.", serious: true },
  same_password: { title: "Same password in several places", advice: "Whoever learns the password of one can log in to all of them.", serious: true },
  old_algorithms: { title: "Old encryption is allowed", advice: "Update the SSH server, then turn off old algorithms in the host.", serious: true },
  weak_key: { title: "Weak keys", advice: "DSA keys and short RSA keys are no longer safe. Make a new key, install it on the servers, then delete the old one.", serious: true },
  agent_forwarding: { title: "Servers that may use your keys", advice: "While you are connected, an administrator of the server can log in elsewhere with your keys. A jump host does not need this." },
  password_login: { title: "Login with a password only", advice: "A key cannot be guessed. Make one under Keys and install it on the server." },
  unused_key: { title: "Keys that no host uses", advice: "If you do not need a key any more, delete it under Keys." },
};

function open(i: RiskItem) {
  if (i.kind === "host" || i.kind === "group") {
    go("hosts");
    (i.kind === "host" ? editHost : editGroup)(i.id);
  } else if (i.kind === "identity") {
    const entry = find("identity", i.id);
    if (entry) openDialog(<IdentityDialog entry={entry} />);
  } else {
    const entry = find("key", i.id);
    if (entry) openDialog(<KeyDetails entry={entry} />);
  }
}
function Finding({ title, advice, items, tone }: { title: string; advice: string; items: RiskItem[]; tone?: "warn" | "bad" }) {
  return (
    <details className="fold" style={{ margin: 0, padding: 0 }}>
      <summary><ChevronRight size={16} aria-hidden /><ShieldAlert size={18} style={{ color: tone && `var(--${tone})`, rotate: "none" }} aria-hidden /><span className="grow">{title}</span><span className="small faint num">{items.length}</span></summary>
      <p className="small soft">{advice}</p>
      <ul className="list">{items.map((i) => <li key={i.id} className="item" style={{ padding: "4px 0" }}><span className="grow cut">{i.title}</span><Button tight aria-label={`Open ${i.title}`} onClick={() => open(i)}>Open</Button></li>)}</ul>
    </details>
  );
}
const Good = ({ children }: { children: ReactNode }) => <div className="row"><ShieldCheck size={18} style={{ color: "var(--ok)" }} aria-hidden /><span>{children}</span></div>;

export function SecurityCheck() {
  const [risks, setRisks] = useState<Risk[]>();
  const [leaks, setLeaks] = useState<LeakReport>();
  const [busy, setBusy] = useState(false);
  const vaults = useStore(library, (l) => l);
  useEffect(() => void core.data<Risk[]>("risks").then(setRisks, () => {}), [vaults]);
  const check = async () => {
    setBusy(true);
    setLeaks(await attempt(core.call<LeakReport>("checkLeaks")));
    setBusy(false);
  };
  return (
    <>
      {risks?.length === 0 && <Good>Nothing to improve was found</Good>}
      {!!risks?.length && <div>{risks.map((r) => <Finding key={r.kind} title={words[r.kind].title} advice={words[r.kind].advice} items={r.items} tone={words[r.kind].serious ? "warn" : undefined} />)}</div>}
      {leaks && !leaks.leaked.length && <Good>{leaks.checked ? `${count(leaks.checked, "password")} checked, not found in any leak` : "No passwords are saved"}</Good>}
      {!!leaks?.leaked.length && <div>{leaks.leaked.map((l, i) => <Finding key={i} title="Leaked password" advice={`Seen ${l.times.toLocaleString()} times in stolen data. Change it on the server first, then here.`} items={l.items} tone="bad" />)}</div>}
      <div><Button disabled={busy} onClick={() => void check()}>{busy ? "Checking…" : "Check for leaked passwords"}</Button></div>
      <p className="small faint">Asks haveibeenpwned.com. No password leaves this {product.here}: only the first 5 characters of its hash are sent, which fit hundreds of passwords.</p>
    </>
  );
}
