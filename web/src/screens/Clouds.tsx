import { Cloud, Ellipsis, Pencil, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { attempt, closeDialog, confirm, core, count, openDialog, openMenu, report, toast, useItems } from "../app/core";
import type { CloudAccount, Entry, Host } from "../core/types";
import { Button, Dialog, IconButton, Input, menuAt, Select, Spinner, Switch, type Choice } from "../ui";

const names: Record<CloudAccount["provider"], string> = { aws: "AWS", digital_ocean: "DigitalOcean", azure: "Azure" };
const blank: CloudAccount = { label: "", provider: "aws", region: "", client_id: "", secret: null, tenant_id: "", subscription_id: "", use_private_ip: false, group_id: null };
const promise = "Read access to the list of machines is enough. The key is kept encrypted in your vault and only sent to the provider.";
const openClouds = () => openDialog(<CloudsDialog />);

function CloudEditor({ entry }: { entry: Entry<CloudAccount> | null }) {
  const [c, put] = useState(entry?.value ?? blank);
  const groups = useItems("group");
  const set = (x: Partial<CloudAccount>) => put({ ...c, ...x });
  const field = (label: string, k: "region" | "client_id" | "tenant_id" | "subscription_id", hint?: string) => <Input label={label} value={c[k]} onChange={(v) => set({ [k]: v.trim() })} placeholder={hint} mono />;
  const save = async () => {
    try {
      if (entry) await core.update("cloud_account", entry.id, c, entry.vault);
      else await core.create("cloud_account", c);
      openClouds();
    } catch (e) {
      report(e);
    }
  };
  return (
    <Dialog title={entry ? entry.value.label : "New cloud account"} onClose={openClouds} onSubmit={() => void save()} foot={<><Button onClick={openClouds}>Cancel</Button><Button type="submit" kind="primary" disabled={!c.label.trim() || !c.secret}>Save</Button></>}>
      <Input label="Name" value={c.label} onChange={(label) => set({ label })} autoFocus />
      <Select label="Provider" value={c.provider} onChange={(v) => set({ provider: v as CloudAccount["provider"] })} options={[["aws", "AWS (EC2)"], ["digital_ocean", "DigitalOcean"], ["azure", "Azure"]]} />
      {c.provider === "aws" && <>{field("Region", "region", "eu-central-1")}{field("Access key ID", "client_id")}</>}
      {c.provider === "azure" && <>{field("Tenant ID", "tenant_id")}{field("Subscription ID", "subscription_id")}{field("Client ID", "client_id")}</>}
      <Input label={{ aws: "Secret access key", digital_ocean: "Access token", azure: "Client secret" }[c.provider]} value={c.secret ?? ""} onChange={(v) => set({ secret: v.trim() || null })} secret />
      <Switch label="Use private addresses" value={c.use_private_ip} onChange={(use_private_ip) => set({ use_private_ip })} />
      <Select label="Put hosts into" value={c.group_id ?? ""} onChange={(v) => set({ group_id: v || null })} options={[["", "A new group"], ...groups.map((g): Choice => [g.id, g.value.label])]} />
    </Dialog>
  );
}
export function CloudsDialog() {
  const clouds = useItems("cloud_account");
  const [busy, setBusy] = useState<string | null>(null);
  const edit = async (c: Entry<CloudAccount>) => {
    const whole = await attempt(core.get("cloud_account", c.id));
    if (whole) openDialog(<CloudEditor entry={whole} />);
  };
  const add = () => openDialog(<CloudEditor entry={null} />);
  const fetchHosts = async (c: Entry<CloudAccount>) => {
    setBusy(c.id);
    const r = await attempt(core.call<{ added: number; updated: number; gone: Entry<Host>[] }>("refreshCloud", c.id));
    setBusy(null);
    if (!r) return;
    toast(`${c.value.label}: ${r.added} new, ${r.updated} updated`, { kind: "ok" });
    if (r.gone.length && (await confirm({ title: `${count(r.gone.length, "host")} no longer ${r.gone.length === 1 ? "exists" : "exist"} at the provider`, text: "Delete them here too?", action: "Delete", danger: true })))
      for (const h of r.gone) await attempt(core.remove(h.id));
  };
  return (
    <Dialog title="Cloud accounts" onClose={closeDialog} foot={<><Button icon={Plus} onClick={add}>Add account</Button><span className="grow" /><Button kind="primary" onClick={closeDialog}>Done</Button></>}>
      <p className="soft">{clouds.length ? promise : `Machines at AWS, DigitalOcean and Azure appear here as hosts. ${promise}`}</p>
      <ul className="list">{clouds.map((c) => (
        <li key={c.id} className="item">
          <Cloud size={18} className="faint" aria-hidden />
          <span className="grow"><div className="cut">{c.value.label}</div><div className="cut sub">{names[c.value.provider]}{c.value.region && ` · ${c.value.region}`}</div></span>
          {busy === c.id ? <Spinner /> : <Button tight disabled={!!busy} onClick={() => void fetchHosts(c)}>Fetch hosts</Button>}
          <IconButton tight label={`More for ${c.value.label}`} icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
            { label: "Edit", icon: Pencil, action: () => void edit(c) },
            { label: "Remove", icon: Trash2, danger: true, action: async () => { if (await confirm({ title: `Remove “${c.value.label}”?`, text: "The hosts that came from it stay.", action: "Remove", danger: true })) await attempt(core.remove(c.id, c.vault)); } },
          ]))} />
        </li>
      ))}</ul>
    </Dialog>
  );
}
