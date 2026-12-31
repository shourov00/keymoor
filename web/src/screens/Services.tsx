import { Ellipsis, Play, RefreshCw, RotateCw, ScrollText, Square } from "lucide-react";
import { useState } from "react";
import { attempt, confirm, count, openMenu, toast } from "../app/core";
import { dash, type Server } from "../app/servers";
import { useStore } from "../app/store";
import type { LogSource, PowerAction } from "../core/types";
import { Button, Empty, IconButton, menuAt, SearchField, Segments, Spinner } from "../ui";
import { AsRoot, percent, useLoaded } from "./Dashboard";

const kindOf = (state: string) => (state === "failed" || state === "dead" ? "bad" : state === "active" || state === "running" ? "ok" : state === "activating" || state === "restarting" || state === "reloading" ? "warn" : "");
const names: Record<string, string> = { active: "Running", inactive: "Stopped", failed: "Failed", activating: "Starting", deactivating: "Stopping", running: "Running", exited: "Stopped", dead: "Failed", paused: "Paused", restarting: "Restarting", created: "Not started", reloading: "Reloading" };

export function Services({ s }: { s: Server }) {
  const root = useStore(s.view, (v) => v.root);
  const { data, error, busy, reload } = useLoaded(async () => (await s.link()).inventory(), [s, root], { of: s, name: "services" });
  const [query, set] = useState("");
  const [only, pick] = useState<"all" | "on" | "bad">("all");
  if (!data) return error ? <Empty icon={Square} title="This did not work" action={<Button icon={RefreshCw} onClick={reload}>Try again</Button>}>{error}</Empty> : <div className="empty"><Spinner /><p>Reading services and containers…</p></div>;
  const q = query.toLowerCase();
  const services = data.services.filter((x) => (!q || `${x.name} ${x.description}`.toLowerCase().includes(q)) && (only === "all" || (only === "on" ? x.state === "active" : x.state === "failed")));
  const containers = data.containers.filter((x) => (!q || `${x.name} ${x.image} ${x.project}`.toLowerCase().includes(q)) && (only === "all" || (only === "on" ? x.state === "running" : x.state !== "running")));
  const ports = data.ports.filter((x) => !q || `${x.port} ${x.program} ${x.address}`.toLowerCase().includes(q));
  const failed = data.services.filter((x) => x.state === "failed").length;

  const act = async (what: "service" | "container", name: string, action: PowerAction) => {
    const short = name.replace(/\.service$/, "");
    if (action !== "start") {
      const ssh = what === "service" && /^sshd?(\.service|@)/.test(name);
      const text = ssh && action === "stop" ? "This is what lets you in. Once it stops you may not get back into this server." : action === "stop" ? "Whoever uses it now is cut off." : "It is away for a moment.";
      if (!(await confirm({ title: `${action === "stop" ? "Stop" : "Restart"} ${short}?`, text, action: action === "stop" ? "Stop" : "Restart", danger: action === "stop" }))) return;
    }
    const link = await attempt(s.link());
    if (link && (await attempt(link[what](name, action))) !== undefined) toast(`${short} was ${{ start: "started", stop: "stopped", restart: "restarted" }[action]}`, { kind: "ok" });
    reload();
  };
  const menu = (what: "service" | "container", name: string, on: boolean, log: LogSource) => (e: React.MouseEvent) =>
    openMenu(menuAt(e, [
      { label: "Show its log", icon: ScrollText, action: () => dash.set({ tab: log.type === "container" ? "containers" : "logs", source: log }) },
      null,
      ...(on ? [{ label: "Restart", icon: RotateCw, action: () => void act(what, name, "restart") }, { label: "Stop", icon: Square, danger: true, action: () => void act(what, name, "stop") }] : [{ label: "Start", icon: Play, action: () => void act(what, name, "start") }]),
    ]));
  return (
    <>
      <div className="row wrap">
        <SearchField className="grow narrow" value={query} onChange={set} placeholder="Filter by name or port" />
        <Segments label="Show" value={only} onChange={pick} options={[{ value: "all", label: "All" }, { value: "on", label: "Running" }, { value: "bad", label: failed ? `Failed (${failed})` : "Failed" }]} />
        <IconButton label="Read again" icon={RefreshCw} className={busy ? "busy" : ""} onClick={reload} />
      </div>
      {error && <div className="note bad"><span>{error}</span></div>}
      {data.has_containers && data.containers_closed && <AsRoot s={s}>This user may not see the containers on this server.</AsRoot>}
      {containers.length > 0 && (
        <section className="chart">
          <header><h3>Containers</h3><span className="chartnote num">{containers.length}</span></header>
          <table className="table"><thead><tr><th>Name</th><th>State</th><th className="right opt">Processor</th><th className="opt">Memory</th><th className="opt wideonly">Ports</th><th><span className="sr">Actions</span></th></tr></thead>
            <tbody>{containers.map((x) => (
              <tr key={x.id}>
                <td title={x.image}><span className="cut">{x.name}</span><span className="cut faint small">{x.project && `${x.project}, `}{x.image}</span></td>
                <td><span className={"chip " + kindOf(x.state)}>{names[x.state] ?? x.state}</span><span className="cut faint small">{x.status}</span></td>
                <td className="right num opt">{x.cpu === null ? "" : percent(x.cpu)}</td>
                <td className="num nowrap opt">{x.memory}</td>
                <td className="opt wideonly"><span className="cut mono small" title={x.ports}>{x.ports}</span></td>
                <td><IconButton tight label={`More for ${x.name}`} icon={Ellipsis} onClick={menu("container", x.name, x.state === "running", { type: "container", name: x.name })} /></td>
              </tr>
            ))}</tbody></table>
        </section>
      )}
      <div className="dashcols">
        <section className="chart">
          <header><h3>Services</h3>{data.has_services && <span className="chartnote num">{services.length}</span>}</header>
          {!data.has_services ? <p className="faint small">This server does not use systemd, so its services cannot be listed.</p> : (
            <table className="table"><thead><tr><th>Name</th><th>State</th><th className="opt">With the server</th><th><span className="sr">Actions</span></th></tr></thead>
              <tbody>{services.map((x) => (
                <tr key={x.name}>
                  <td title={x.description}><span className="cut">{x.name.replace(/\.service$/, "")}</span><span className="cut faint small">{x.description}</span></td>
                  <td><span className={"chip " + kindOf(x.state)} title={x.detail}>{x.state === "active" && x.detail === "exited" ? "Done" : (names[x.state] ?? x.state)}</span></td>
                  <td className="opt small soft">{x.enabled === null ? "" : x.enabled ? "Starts" : "Does not start"}</td>
                  <td><IconButton tight label={`More for ${x.name}`} icon={Ellipsis} onClick={menu("service", x.name, x.state === "active", { type: "service", name: x.name })} /></td>
                </tr>
              ))}</tbody></table>
          )}
          {data.has_services && !services.length && <p className="faint small">{only === "bad" ? "No service has failed." : "Nothing matches."}</p>}
        </section>
        <section className="chart">
          <header><h3>Open ports</h3><span className="chartnote num">{count(ports.filter((p) => p.public).length, "reachable from outside", "reachable from outside")}</span></header>
          <table className="table short"><thead><tr><th>Port</th><th>Program</th><th>Reachable</th></tr></thead>
            <tbody>{ports.map((p) => (
              <tr key={`${p.protocol}${p.address}:${p.port}`}><td className="num mono">{p.port}<span className="faint">/{p.protocol}</span></td><td><span className="cut">{p.program || <span className="faint">not shown to this user</span>}</span></td><td title={p.address}>{p.public ? <span className="chip info">Everywhere</span> : <span className="chip">This server only</span>}</td></tr>
            ))}</tbody></table>
          <p className="faint small">A firewall in front of the server can still block a port that is listed as reachable.</p>
        </section>
      </div>
    </>
  );
}
