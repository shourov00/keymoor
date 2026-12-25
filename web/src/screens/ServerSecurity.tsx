import { Ban, ExternalLink, HeartPulse, RefreshCw, ShieldAlert, ShieldCheck } from "lucide-react";
import { useState } from "react";
import { ago, attempt, confirm, count, find, setPreference, title, toast, usePreference } from "../app/core";
import { monitorOf, monitors, showMonitor } from "../app/monitors";
import type { Server } from "../app/servers";
import { useStore } from "../app/store";
import type { Finding, Fix, Level, SecurityFacts, WazuhAgent } from "../core/types";
import { Button, Dialog, Empty, IconButton, Input, Spinner } from "../ui";
import { AsRoot, useLoaded } from "./Dashboard";
import { monitorServer } from "./Monitor";
import { More } from "./parts";

export const levelKind: Record<Level, string> = { danger: "bad", warning: "warn", notice: "", fine: "ok" };
const fixes: Record<Fix, { button: string; title: string; text: string; action: string; done: string }> = {
  keys_only: {
    button: "Allow keys only",
    title: "Stop accepting passwords over SSH?",
    text: "Nobody can log in to this server with a password any more, only with a key. The app then tries to get in with a key itself and takes the change back if it cannot. Whoever is logged in stays logged in.",
    action: "Allow keys only",
    done: "Only keys can log in now",
  },
  guard: {
    button: "Install fail2ban",
    title: "Install fail2ban on this server?",
    text: "It comes from the system's own packages. After a few wrong passwords from one address, that address is locked out for an hour.",
    action: "Install",
    done: "fail2ban is watching the SSH server",
  },
  auto_updates: {
    button: "Install them by themselves",
    title: "Let security updates install themselves?",
    text: "The system's own updater installs security updates every day. Other updates and restarts stay with you.",
    action: "Turn on",
    done: "Security updates install themselves now",
  },
};

export function Findings({ list, fix }: { list: Finding[]; fix?: (f: Fix) => void }) {
  return (
    <ul className="findings">{list.map((f) => (
      <li key={f.id}>
        <span className={"dot " + levelKind[f.level]} aria-hidden />
        <span className="grow"><b>{f.title}</b>{f.text && <span className="small soft">{f.text}</span>}</span>
        {f.fix && fix && <Button tight onClick={() => fix(f.fix!)}>{fixes[f.fix].button}</Button>}
      </li>
    ))}</ul>
  );
}

type Link = Awaited<ReturnType<Server["link"]>>;
type Change = (name: string, done: string, run: (l: Link) => Promise<unknown>) => Promise<void>;

function ConnectWazuh({ s, agent, change, close }: { s: Server; agent: WazuhAgent; change: Change; close: () => void }) {
  const kept = usePreference("wazuhServer");
  const [manager, setManager] = useState(agent.manager && agent.manager !== "MANAGER_IP" ? agent.manager : kept);
  const [password, setPassword] = useState("");
  const [name, setName] = useState(title(find("host", s.host)!.value));
  const [version, setVersion] = useState("");
  const [dashboard, setDashboard] = useState(usePreference("wazuhDashboard"));
  const fits = /^[A-Za-z0-9][A-Za-z0-9.:_-]*$/.test(manager.trim());
  const go = () => {
    const m = manager.trim();
    void setPreference("wazuhServer", m);
    void setPreference("wazuhDashboard", dashboard.trim());
    close();
    void change("wazuh", agent.installed ? `The agent now reports to ${m}` : "The Wazuh agent is on and looks for your Wazuh server", (l) => l.wazuhInstall(m, name, password, version));
  };
  return (
    <Dialog title={agent.installed ? "Point the Wazuh agent elsewhere" : "Connect this server to Wazuh"} onClose={close} onSubmit={go} foot={<><Button onClick={close}>Cancel</Button><Button kind="primary" type="submit" disabled={!fits}>{agent.installed ? "Change" : "Install the agent"}</Button></>}>
      {!agent.installed && <p>The Wazuh agent comes from packages.wazuh.com and runs as the administrator. It reads this server's logs, watches files for changes and looks for known weaknesses, and sends that to your Wazuh server, which judges it.</p>}
      <Input label="Your Wazuh server" value={manager} onChange={setManager} mono placeholder="wazuh.example.com" error={manager.trim() && !fits ? "A name or an address, without https:// and without a port." : undefined} hint="Its name or address as this server reaches it. Ports 1514 and 1515 must be open there." />
      <Input label="Password for new agents" value={password} onChange={setPassword} secret hint="Only if your Wazuh server asks for one. This app does not keep it." />
      <More used={false}>
        {!agent.installed && <Input label="Name on the Wazuh server" value={name} onChange={setName} />}
        {!agent.installed && <Input label="Agent version" value={version} onChange={setVersion} mono placeholder="newest" hint="An agent must not be newer than your Wazuh server. Give the server's version if it is an older one, such as 4.9.2." />}
        <Input label="Address of your Wazuh dashboard" value={dashboard} onChange={setDashboard} mono placeholder="https://wazuh.example.com" hint="Only to open it from here." />
      </More>
    </Dialog>
  );
}

/** The Wazuh agent on this server. What it finds is shown by Wazuh itself. */
function Wazuh({ s, agent, change }: { s: Server; agent: WazuhAgent; change: Change }) {
  const [asks, ask] = useState(false);
  const dashboard = usePreference("wazuhDashboard");
  const [chip, kind] = !agent.installed ? ["Not connected", ""] : agent.server ? ["Wazuh server", "info"] : !agent.known ? ["Installed", ""] : !agent.running ? ["Stopped", "bad"]
    : agent.status === "connected" ? ["Connected", "ok"] : agent.status === "pending" ? ["Waiting for the Wazuh server", "warn"] : ["Cannot reach the Wazuh server", "bad"];
  const remove = async () => {
    if (await confirm({ title: "Remove the Wazuh agent from this server?", text: "Your Wazuh server stops hearing from this server. What it already knows stays there.", action: "Remove", danger: true })) await change("wazuh", "The Wazuh agent is gone", (l) => l.wazuhRemove());
  };
  const open = /^https?:\/\/./.test(dashboard) && <Button tight icon={ExternalLink} onClick={() => window.open(dashboard, "_blank", "noopener")}>Open Wazuh</Button>;
  return (
    <section className="chart">
      <header><h3>Wazuh</h3><span className={"chip " + kind}>{chip}</span><span className="grow" />{agent.installed && open}</header>
      {!agent.installed ? <>
        <p className="soft">Wazuh is a free security platform that reads logs, watches files for changes and looks for known weaknesses on many servers at once. It needs a Wazuh server of your own, on another machine or in Docker. This server then gets its agent.</p>
        <div className="row"><Button onClick={() => ask(true)}>Connect to Wazuh…</Button></div>
      </> : agent.server ? <p className="soft">This machine is a Wazuh server itself. Other servers send it what their agents see.</p>
        : !agent.known ? <p className="soft">The Wazuh agent is on this server. Only an administrator can see how it is doing.</p> : <>
          <dl className="facts">
            <div><dt>Reports to</dt><dd className="mono">{agent.manager}</dd></div>
            <div><dt>Last answer</dt><dd>{agent.heard || "None so far"}</dd></div>
            <div><dt>Version</dt><dd>{agent.version}</dd></div>
          </dl>
          {agent.running && agent.status !== "connected" && <p className="small soft">The agent runs, but your Wazuh server has not answered. Check that {agent.manager} is right, that ports 1514 and 1515 are open there, and whether it asks for a password.</p>}
          <div className="row"><Button tight onClick={() => ask(true)}>Point elsewhere…</Button><Button tight onClick={() => void remove()}>Remove…</Button></div>
        </>}
      {asks && <ConnectWazuh s={s} agent={agent} change={change} close={() => ask(false)} />}
    </section>
  );
}

export function ServerSecurity({ s }: { s: Server }) {
  const root = useStore(s.view, (v) => v.root);
  const { data, error, busy, reload } = useLoaded(async () => (await s.link()).security(), [s, root], { of: s, name: "security", first: async () => (await s.link()).securityQuick() });
  const tries = useLoaded(async () => (await s.link()).logins(1440), [s, root], { of: s, name: "logins 1440" });
  useStore(monitors, (m) => m.list);
  const [address, setAddress] = useState("");
  const [working, setWorking] = useState("");
  if (!data) return error ? <Empty icon={ShieldAlert} title="This did not work" action={<Button icon={RefreshCw} onClick={reload}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Looking at how this server is locked…</p></div>;
  const f: SecurityFacts = data.facts;
  const open = data.findings.filter((x) => x.level !== "fine");
  const fine = data.findings.filter((x) => x.level === "fine");
  const worst = open.some((x) => x.level === "danger") ? "bad" : open.some((x) => x.level === "warning") ? "warn" : open.length ? "" : "ok";
  const watched = monitorOf(s.host);

  /** Changes need the administrator; asks for that first. */
  const change: Change = async (name, done, run) => {
    if (!root && !(await s.setRoot(true))) return;
    setWorking(name);
    const link = await attempt(s.link());
    if (link && (await attempt(run(link))) !== undefined) toast(done, { kind: "ok" });
    setWorking("");
    reload();
  };
  const fix = async (x: Fix) => {
    const t = fixes[x];
    if (await confirm({ title: t.title, text: t.text, action: t.action })) await change(x, t.done, (l) => l.fix(x));
  };
  const block = async (a: string) => {
    if (!(await confirm({ title: `Block ${a}?`, text: "Nothing from this address reaches the server any more, on any port. You can take it back here.", action: "Block", danger: true }))) return;
    await change("block", `${a} is blocked`, (l) => l.block(a));
    setAddress("");
  };
  const blocked = new Set(f.blocked.map((b) => b.address));
  const guessers = (tries.data?.addresses ?? []).filter((a) => !blocked.has(a.name) && a.name !== f.from).slice(0, 5);
  const keys = (user: string) => f.keys.filter((k) => k.user === user);
  return (
    <>
      <div className={"verdict " + worst} role="status"><span className="verdictmark" aria-hidden />
        <span className="grow"><b>{open.length ? `${count(open.length, "thing")} to look at` : "Nothing to change"}</b>
          <span className="small soft">{count(fine.length, "check")} fine{tries.data ? (tries.data.failed ? `. ${count(tries.data.failed, "wrong login")} in the last 24 hours from ${count(tries.data.address_count, "address", "addresses")}` : ". No wrong logins in the last 24 hours") : ""}.</span></span>
        {working && <Spinner />}
        <IconButton label="Look again" icon={RefreshCw} className={busy ? "busy" : ""} onClick={reload} />
      </div>
      {error && <div className="note bad"><span>{error}</span></div>}
      {!f.complete && <AsRoot s={s}>An ordinary user cannot see passwords, other people's keys or the firewall.</AsRoot>}
      {open.length > 0 && <section className="chart"><header><h3>What to change</h3></header><Findings list={open} fix={(x) => void fix(x)} /></section>}
      {watched?.kind === "server" && watched.security
        ? <div className="note"><HeartPulse size={18} aria-hidden /><span className="grow">Your monitor tells you when somebody new logs in or when users, keys or open ports change.</span><Button tight onClick={() => showMonitor(watched.id)}>What happened</Button></div>
        : <div className="note"><HeartPulse size={18} aria-hidden /><span className="grow">This is how it looks now. A monitor tells you around the clock when somebody new logs in or something here changes.</span><Button tight onClick={() => void monitorServer(s.host)}>Watch around the clock</Button></div>}
      <div className="dashcols">
        <section className="chart">
          <header><h3>Who can get in</h3><span className="chartnote num">{count(f.keys.length, "key")}</span></header>
          <table className="table"><thead><tr><th>User</th><th>Rights</th><th>Keys that may log in</th></tr></thead>
            <tbody>{f.accounts.map((a) => (
              <tr key={a.name}>
                <td><span className="cut">{a.name}</span><span className="cut faint small mono">{a.shell}</span></td>
                <td>{a.uid === 0 ? <span className="chip accent">Administrator</span> : a.admin ? <span className="chip info">May use sudo</span> : <span className="chip">Ordinary</span>}{a.no_password && <span className="chip bad">No password</span>}</td>
                <td>{keys(a.name).length ? keys(a.name).map((k) => <span key={k.fingerprint} className="cut small" title={k.fingerprint}>{k.comment || k.fingerprint}<span className="faint"> {k.kind}</span></span>) : <span className="faint small">{f.complete ? "None" : "Not shown to this user"}</span>}</td>
              </tr>
            ))}</tbody></table>
        </section>
        <section className="chart">
          <header><h3>Kept out</h3><span className="chartnote num">{f.blocked.length || ""}</span></header>
          {f.blocked.length > 0 && <table className="table short"><tbody>{f.blocked.map((b) => (
            <tr key={b.address + b.by}><td className="mono">{b.address}</td><td className="small soft">{b.by === "fail2ban" ? "by fail2ban, for a while" : b.by === "iptables" ? "until the server restarts" : `by ${b.by}`}</td>
              <td className="right"><Button tight onClick={() => void change("unblock", `${b.address} may come back`, (l) => l.unblock(b.address))}>Let in</Button></td></tr>
          ))}</tbody></table>}
          {guessers.length > 0 && <>
            <h4 className="small soft">Guessed passwords most often today</h4>
            <table className="table short"><tbody>{guessers.map((g) => (
              <tr key={g.name}><td className="mono">{g.name}</td><td className="small soft num">{count(g.count, "try", "tries")}</td><td className="right"><Button tight icon={Ban} onClick={() => void block(g.name)}>Block</Button></td></tr>
            ))}</tbody></table>
          </>}
          <form className="row" style={{ alignItems: "flex-end" }} onSubmit={(e) => { e.preventDefault(); if (address.trim()) void block(address.trim()); }}>
            <Input label="Block an address" value={address} onChange={setAddress} mono placeholder="203.0.113.7" className="grow" />
            <Button type="submit" disabled={!address.trim()}>Block</Button>
          </form>
          {tries.data?.logins[0] && <p className="faint small">Last login: {tries.data.logins[0].user} from <span className="mono">{tries.data.logins[0].address}</span>, {ago(tries.data.logins[0].at)}.</p>}
        </section>
      </div>
      <Wazuh s={s} agent={data.wazuh} change={change} />
      {fine.length > 0 && <section className="chart"><header><h3>What is fine</h3><ShieldCheck size={15} className="faint" aria-hidden /></header><Findings list={fine} /></section>}
    </>
  );
}
