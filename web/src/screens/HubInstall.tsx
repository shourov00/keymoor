import { CircleAlert, Ellipsis, Eye, Lock, Package, Plus, Server as ServerIcon, Trash2, Undo2, Unplug, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, closeDialog, confirm, find, openDialog, openMenu, title, toast } from "../app/core";
import { monitors, refreshMonitors, seen, seenAt } from "../app/monitors";
import { hasUpdate, install, join, leave, look, remote, serverName, uninstall, waitsNow, type Remote, type Step } from "../app/remote";
import { useStore } from "../app/store";
import type { CoreError } from "../core/client";
import type { HubOnServer } from "../core/types";
import { Button, Dialog, IconButton, menuAt, Spinner } from "../ui";
import { monitorServer, setUpServer, showHub, stateOf } from "./Monitor";
import { HostPicker } from "./parts";

export const installOn = (host: string) => openDialog(<HubInstall host={host} />);
export const chooseServer = () => openDialog(<HostPicker title="Which server?" done={([h]) => h && setTimeout(() => installOn(h))} />);
const addServer = () => openDialog(<HostPicker title="Which server?" done={([h]) => h && setTimeout(() => void monitorServer(h))} />);
const steps: Record<Exclude<Step, number>, string> = { connecting: "Logging in…", starting: "Starting it…", "signing-in": "Connecting this device…" };

function HubInstall({ host }: { host: string }) {
  const h = find("host", host)!.value;
  const name = title(h);
  const mine = remote.value.all.some((r) => r.server === host);
  const [found, setFound] = useState<HubOnServer | null>(null);
  const [problem, setProblem] = useState("");
  const [step, setStep] = useState<Step | null>(null);
  const fail = (e: unknown) => setProblem((e as CoreError).kind === "cancelled" ? "Without logging in this is not possible." : (e as Error).message);
  const check = () => {
    setProblem("");
    look(host).then((f) => (setFound(f), setProblem(f.problem ?? "")), fail);
  };
  useEffect(check, []);
  const joins = !!found?.build && !mine;
  const go = async () => {
    setProblem("");
    try {
      await (joins ? join(host, setStep) : install(host, found!, setStep));
      closeDialog();
      if (!mine) {
        await refreshMonitors();
        const { list } = monitors.value;
        if (list && !list.some((m) => m.kind === "server")) setUpServer(host);
      }
      toast(joins ? "This device is connected to the monitor" : `The monitor runs on ${name}`, { kind: "ok" });
    } catch (e) {
      fail(e);
      setStep(null);
    }
  };
  const row = (Icon: LucideIcon, what: string, text: string) => <div className="row" style={{ alignItems: "flex-start" }}><Icon size={18} className="faint" aria-hidden /><span className="grow"><b>{what}</b><div className="small soft">{text}</div></span></div>;
  return (
    <Dialog title={!found?.build ? "Install the monitor" : mine ? "Update the monitor" : "Already installed"} onClose={() => step === null && closeDialog()} onSubmit={() => found && !found.problem && step === null && void go()}
      foot={<><Button onClick={closeDialog} disabled={step !== null}>Cancel</Button><Button kind="primary" type="submit" disabled={!found || !!found.problem || step !== null}>{!found?.build ? "Install" : mine ? "Update" : "Connect"}</Button></>}>
      {step !== null && <div className="row" role="status">{typeof step === "number" ? <><progress className="grow" value={step} aria-label="Copying the program" /><span className="small num">{Math.round(step * 100)}%</span></> : <><Spinner />{steps[step]}</>}</div>}
      {problem && <p className="note bad" role="alert"><CircleAlert size={18} aria-hidden /><span className="grow">{problem}</span>{!found && <Button tight onClick={check}>Try again</Button>}</p>}
      {!found && !problem && <div className="row"><Spinner />Looking at {name}…</div>}
      {found && !found.problem && (found.build
        ? <p>{mine ? `The monitor on ${name} stops for a few seconds. What it watches, its history and who is told all stay. If the new version does not start, the old one comes back.` : `The monitor runs on ${name} already. This device joins it and sees the same as your others.`}</p>
        : <>
          {row(ServerIcon, "Where", name === h.address ? name : `${name}, ${h.address}`)}
          {row(Package, "What", "One small program, about 14 MB, that starts by itself after a reboot.")}
          {row(Lock, "Safe", "It has no rights on the server, gets no passwords or keys of yours, and opens nothing to the internet. The app reaches it through SSH.")}
          {row(Eye, "What it knows", "The addresses it checks, and how to send you messages. They are stored on the server.")}
          {row(Undo2, "Undo", "You can remove it completely under Notifications.")}
          <p className="small faint">It cannot tell you when {name} itself is down, so best choose a server other than your most important one. Installing needs administrator rights there; the app asks for a password if it has to.</p>
        </>)}
    </Dialog>
  );
}

const states = { bad: "Something is down", warn: "Needs a look", ok: "Everything is up", "": "" };
/** Every monitor this app knows, its own first. */
export function HubBar() {
  const { at, all } = useStore(remote, (r) => r);
  const by = useStore(seen, (s) => s.by);
  return (
    <div className="hubbar" role="group" aria-label="Servers with a monitor">
      {[null, ...all].map((hub: Remote | null) => {
        const { list, problem } = seenAt(by, hub);
        const state = problem ? "warn" : stateOf(list ?? []);
        return <button key={hub?.server ?? ""} type="button" className="chip" aria-pressed={hub === at} title={problem || undefined} onClick={() => void showHub(hub)}><span className={"dot " + state} title={states[state]} />{hub ? serverName(hub) : "This device"}</button>;
      })}
      <button type="button" className="chip" onClick={addServer}><Plus size={14} aria-hidden />Add server…</button>
    </div>
  );
}

/** Where the monitor on the screen runs. */
export function HubPlace() {
  const at = useStore(remote, (r) => r.at);
  const waits = useStore(remote, waitsNow);
  const removing = useStore(remote, (r) => !!r.at && r.removing.includes(r.at.server));
  const [update, setUpdate] = useState(false);
  useEffect(() => {
    let here = true;
    setUpdate(false);
    if (at && !waits && !removing) hasUpdate().then((u) => here && setUpdate(u), () => {});
    return () => void (here = false);
  }, [at, waits, removing]);
  const remove = async (at: Remote) => {
    if (!(await confirm({ title: `Remove the monitor from ${serverName(at)}?`, text: "Nothing is watched any more, and nobody is told. The list, its history and who is told are deleted from the server.", action: "Remove", danger: true }))) return;
    if (await attempt(uninstall(at).then(() => true))) toast(`The monitor is removed from ${serverName(at)}`, { kind: "ok" });
  };
  const disconnect = async (at: Remote) => {
    if (!(await confirm({ title: `Disconnect from the monitor on ${serverName(at)}?`, text: "It goes on watching and telling the others. To connect this device again, choose the same server.", action: "Disconnect" }))) return;
    if (await attempt(leave(at).then(() => true))) toast(`This device is disconnected from ${serverName(at)}`, { kind: "ok" });
  };
  if (at && removing) return <section className="chart thisdevice" role="status"><Spinner /><span className="grow"><h3>Removing the monitor from {serverName(at)}…</h3><p className="small soft">You can go on working meanwhile.</p></span></section>;
  return (
    <section className="chart thisdevice">
      <span className={"kindmark " + (at ? "ok" : "")}><ServerIcon size={18} aria-hidden /></span>
      <span className="grow"><h3>{at ? `Runs on ${serverName()}` : "Runs on this device"}</h3><p className="small soft">{at ? "It watches around the clock. This app reaches it through SSH." : "It watches only while this app is open. On one of your servers it goes on when this device is off, and the app puts it there for you."}</p></span>
      {at ? <>
        {update && <Button onClick={() => installOn(at.server)}>Update</Button>}
        <IconButton label="More for the monitor" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
          { label: "Disconnect this device", icon: Unplug, action: () => void disconnect(at) },
          { label: "Remove from the server", icon: Trash2, danger: true, action: () => void remove(at) },
        ]))} />
      </> : <Button kind="primary" onClick={chooseServer}>Install on a server</Button>}
    </section>
  );
}
