import { product } from "../product";
import { AtSign, BellRing, CircleAlert, CircleHelp, Ellipsis, ExternalLink, Hash, Megaphone, MonitorSmartphone, Pencil, Plus, Send, Trash2, Webhook, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, closeDialog, confirm, openDialog, openMenu, report, toast } from "../app/core";
import { monitors, refreshChannels, removeChannel, tellHere, thisDevice, type Channel, type Here } from "../app/monitors";
import { useStore } from "../app/store";
import { hub } from "../core/hub";
import { Button, Dialog, IconButton, Input, menuAt, Select, Spinner, Switch, TextArea } from "../ui";

const ways: Record<Channel["kind"], { name: string; icon: LucideIcon }> = {
  push: { name: "Browser or Home Screen app", icon: MonitorSmartphone },
  email: { name: "Email", icon: AtSign },
  telegram: { name: "Telegram", icon: Send },
  slack: { name: "Slack", icon: Hash },
  discord: { name: "Discord", icon: Hash },
  ntfy: { name: "ntfy", icon: Megaphone },
  webhook: { name: "Webhook", icon: Webhook },
};
const why: Record<Exclude<Here, "on" | "off">, string> = {
  blocked: "Notifications from this site are blocked here. Allow them in the browser's settings for this site, then come back.",
  "home-screen": "On an iPhone or iPad this works from the Home Screen: tap Share, then “Add to Home Screen”, open the app from there and turn it on here.",
  insecure: "Browsers allow this only when the hub is opened through https, or on the computer it runs on.",
  impossible: `This ${product.here} cannot receive messages while the app is closed. Try another one, or add another way below.`,
};

const test = async (id: number) => (await attempt(hub(`channels/${id}/test`, { method: "POST" }).then(() => true))) && toast("A test message is on its way", { kind: "ok" });
function turn({ problem, device, ...c }: Channel, on: boolean) {
  // Shown at once; the hub's answer decides.
  monitors.set((m) => ({ channels: m.channels!.map((x) => (x.id === c.id ? { ...x, on } : x)) }));
  void attempt(hub(`channels/${c.id}`, { method: "PUT", body: { ...c, on } })).finally(() => attempt(refreshChannels()));
}
export function Notifications() {
  const channels = useStore(monitors, (m) => m.channels);
  const here = useStore(thisDevice, (h) => h);
  const [busy, set] = useState(false);
  const turnOn = async () => {
    set(true);
    const id = await attempt(tellHere());
    set(false);
    if (id !== undefined) await test(id);
  };
  const others = (Object.keys(ways) as Channel["kind"][]).filter((k) => k !== "push").map((k) => ({ label: ways[k].name, icon: ways[k].icon, action: () => openDialog(<ChannelDialog kind={k} />) }));
  if (!channels) return <div className="empty"><Spinner /></div>;
  return (
    <>
      <section className="chart thisdevice">
        <span className={"kindmark " + (here.state === "on" ? "ok" : "")}><BellRing size={18} aria-hidden /></span>
        <span className="grow"><h3>This device</h3><p className="small soft">{here.state === "on" ? "Gets a message when something goes down or comes back, also while the app is closed." : here.state === "off" ? "Get a message here when something goes down or comes back, also while the app is closed. The hub must be running, not this device." : why[here.state]}</p></span>
        {here.state === "off" && <Button kind="primary" disabled={busy} onClick={() => void turnOn()}>Turn on</Button>}
      </section>
      <div className="row"><h2 className="sectionhead grow">Everyone who is told</h2><Button icon={Plus} onClick={(e) => openMenu(menuAt(e, others))}>Add another way</Button></div>
      {!channels.length ? <p className="faint small">Nobody yet. Turn it on for this device, or add email, Telegram, Slack, Discord, ntfy or a webhook.</p> : (
        <ul className="monitors ways">{channels.map((c) => {
          const { icon: Icon, name } = ways[c.kind];
          return (
            <li key={c.id}><div>
              <span className="kindmark"><Icon size={18} aria-hidden /></span>
              <span className="monitorname grow"><span className="cut name">{c.name}{c.device === here.id && here.id && <span className="chip accent">This device</span>}</span>
                <span className={"small " + (c.problem ? "bad" : "faint cut")}>{c.problem ? `The last message did not arrive: ${c.problem}` : c.kind === "email" ? String(c.to) : name}</span></span>
              <Button tight onClick={() => void test(c.id)}>Test</Button>
              <input type="checkbox" role="switch" aria-label={`Tell ${c.name}`} checked={c.on} onChange={(e) => turn(c, e.target.checked)} />
              <IconButton label={`More for ${c.name}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
                ...(c.kind === "push" ? [] : [{ label: "Edit", icon: Pencil, action: () => openDialog(<ChannelDialog kind={c.kind} old={c} />) }]),
                { label: "Remove", icon: Trash2, danger: true, action: async () => { if (await confirm({ title: `Stop telling “${c.name}”?`, text: "It gets no more messages.", action: "Remove", danger: true })) await attempt(removeChannel(c)); } },
              ]))} />
            </div></li>
          );
        })}</ul>
      )}
      <p className="small faint">The hub has to send these on its own while you are away, so their passwords and tokens are stored there, readable to whoever controls that machine. Your vault is not.</p>
    </>
  );
}

function ChannelDialog({ kind, old }: { kind: Channel["kind"]; old?: Channel }) {
  const [d, change] = useState<Record<string, string>>({ name: ways[kind].name, ...(kind === "email" && { security: "tls", port: "465" }), ...(Object.fromEntries(Object.entries(old ?? {}).filter(([k, v]) => v !== null && !["id", "problem", "on"].includes(k)).map(([k, v]) => [k, String(v)]))) });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const set = (k: string) => (v: string) => (change({ ...d, [k]: v }), setError(""));
  const field = (k: string, label: string, more: object = {}) => <Input label={label} value={d[k] ?? ""} onChange={set(k)} {...more} />;
  const save = async () => {
    setBusy(true);
    try {
      const body = { ...d, kind, on: old?.on ?? true, ...(kind === "email" && { port: Number(d.port) }) };
      const id = old ? (await hub(`channels/${old.id}`, { method: "PUT", body }), old.id) : (await hub<{ id: number }>("channels", { body })).id;
      await refreshChannels();
      closeDialog();
      // Whether it really works shows only when something is sent.
      await test(id);
      await refreshChannels();
    } catch (e) {
      const text = (e as Error).message;
      setError(text.charAt(0).toUpperCase() + text.slice(1) + ".");
      setBusy(false);
    }
  };
  return (
    <Dialog title={ways[kind].name} onClose={closeDialog} onSubmit={() => void save()} foot={<><Button onClick={closeDialog}>Cancel</Button><Button kind="primary" type="submit" disabled={busy}>Save and test</Button></>}>
      {field("name", "Name", { autoFocus: !old })}
      {kind === "email" && <>
        {field("to", "Send to", { placeholder: "me@example.com", hint: "Several with commas." })}
        {field("from", "From", { placeholder: "Hub <hub@example.com>" })}
        <div className="pair">{field("host", "Mail server", { placeholder: "smtp.example.com", mono: true })}{field("port", "Port", { inputMode: "numeric", mono: true })}</div>
        <Select label="Encryption" value={d.security} onChange={(v) => change({ ...d, security: v, port: { tls: "465", starttls: "587", none: "25" }[v]! })} options={[["tls", "TLS"], ["starttls", "STARTTLS"], ["none", "None"]]} />
        <div className="half">{field("user", "Username", { mono: true })}{field("password", "Password", { secret: true })}</div>
        <p className="small faint"><CircleHelp size={13} aria-hidden /> Gmail and iCloud need a password made for one app, not your normal one.</p>
      </>}
      {kind === "telegram" && <>{field("token", "Bot token", { secret: true, hint: "Write to @BotFather in Telegram, send /newbot, and copy the token it gives you." })}{field("chat", "Chat", { mono: true, hint: "Your numeric id, which @userinfobot tells you. Send your new bot a message first." })}</>}
      {(kind === "slack" || kind === "discord") && field("url", "Webhook address", { secret: true, hint: kind === "slack" ? "From an app with “Incoming Webhooks” in your workspace." : "Channel settings, Integrations, Webhooks." })}
      {kind === "ntfy" && <>{field("url", "Topic address", { placeholder: "https://ntfy.sh/a-name-nobody-guesses", mono: true, hint: "Everyone who knows the topic can read it, unless your server asks for a token." })}{field("token", "Token", { secret: true })}</>}
      {kind === "webhook" && field("url", "Address", { placeholder: "https://example.com/hook", mono: true, hint: "Gets a POST with JSON: monitor, tone, title, text, at." })}
      {error && <p className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span>{error}</span></p>}
    </Dialog>
  );
}

interface Page { on: boolean; title: string; text: string; monitors: number[] }
export function StatusPage() {
  const list = useStore(monitors, (m) => m.list);
  const [p, set] = useState<Page | null>(null);
  useEffect(() => void hub<Page>("status").then(set, report), []);
  if (!p || !list) return <div className="empty"><Spinner /></div>;
  const save = async (next: Page) => {
    set(next);
    if (await attempt(hub("status", { method: "PUT", body: next }).then(() => true))) toast(next.on ? "The status page is up to date" : "The status page is off", { kind: "ok" });
  };
  return (
    <form className="col statuspage" onSubmit={(e) => { e.preventDefault(); void save(p); }}>
      <Switch label="Show a status page to everyone" hint="Anyone who can reach the hub sees the names you choose below and how they did in the last 90 days. No addresses, and not what went wrong." value={p.on} onChange={(on) => void save({ ...p, on })} />
      {p.on && <a className="row" href="/status" target="_blank" rel="noopener">{location.origin}/status<ExternalLink size={14} aria-hidden /></a>}
      <Input label="Title" value={p.title} onChange={(title) => set({ ...p, title })} placeholder="Status" />
      <TextArea label="Text above the list" rows={3} value={p.text} onChange={(text) => set({ ...p, text })} />
      <h3 className="divide">Shown on the page</h3>
      {!list.length && <p className="small faint">There is no monitor yet.</p>}
      {list.map((m) => <Switch key={m.id} label={m.name} value={p.monitors.includes(m.id)} onChange={(on) => set({ ...p, monitors: on ? [...p.monitors, m.id] : p.monitors.filter((x) => x !== m.id) })} />)}
      <div><Button kind="primary" type="submit">Save</Button></div>
    </form>
  );
}
