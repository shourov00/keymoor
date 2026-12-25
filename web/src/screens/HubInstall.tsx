import { CircleAlert, Ellipsis, Eye, Lock, Package, Server as ServerIcon, Trash2, Undo2, Unplug, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, closeDialog, confirm, find, openDialog, openMenu, report, title, toast } from "../app/core";
import { monitors, refreshChannels, refreshMonitors } from "../app/monitors";
import { hasUpdate, install, join, leave, look, remote, serverName, uninstall, type Step } from "../app/remote";
import { useStore } from "../app/store";
import type { CoreError } from "../core/client";
import type { HubOnServer } from "../core/types";
import { Button, Dialog, IconButton, menuAt, Spinner } from "../ui";
import { HostPicker } from "./parts";

const again = () => {
  monitors.set({ list: null, channels: null, address: null, problem: "", open: null });
  void refreshMonitors();
  void refreshChannels().catch(report);
};
export const chooseServer = () => openDialog(<HostPicker title="Which server?" done={([h]) => h && setTimeout(() => openDialog(<HubInstall host={h} />))} />);
const steps: Record<Exclude<Step, number>, string> = { connecting: "Logging in…", starting: "Starting it…", "signing-in": "Connecting this device…" };

function HubInstall({ host }: { host: string }) {
  const h = find("host", host)!.value;
  const name = title(h);
  const mine = remote.value.at?.server === host;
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
      again();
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

/** Where the monitor of this app runs. */
export function HubPlace() {
  const { at, waits } = useStore(remote, (r) => r);
  const [update, setUpdate] = useState(false);
  useEffect(() => {
    let here = true;
    setUpdate(false);
    if (at && !waits) hasUpdate().then((u) => here && setUpdate(u), () => {});
    return () => void (here = false);
  }, [at, waits]);
  const remove = async () => {
    if (!(await confirm({ title: `Remove the monitor from ${serverName()}?`, text: "Nothing is watched any more, and nobody is told. The list, its history and who is told are deleted from the server.", action: "Remove", danger: true }))) return;
    if (await attempt(uninstall().then(() => true))) (again(), toast("The monitor is removed", { kind: "ok" }));
  };
  const disconnect = async () => {
    if (!(await confirm({ title: "Disconnect from the monitor?", text: "It goes on watching and telling the others. To connect this device again, choose the same server.", action: "Disconnect" }))) return;
    await attempt(leave());
    again();
  };
  return (
    <section className="chart thisdevice">
      <span className={"kindmark " + (at ? "ok" : "")}><ServerIcon size={18} aria-hidden /></span>
      <span className="grow"><h3>{at ? `Runs on ${serverName()}` : "Runs on this device"}</h3><p className="small soft">{at ? "It watches around the clock. This app reaches it through SSH." : "It watches only while this app is open. On one of your servers it goes on when this device is off, and the app puts it there for you."}</p></span>
      {at ? <>
        {update && <Button onClick={() => openDialog(<HubInstall host={at.server} />)}>Update</Button>}
        <IconButton label="More for the monitor" icon={Ellipsis} onClick={(e) => openMenu(menuAt(e, [
          { label: "Disconnect this device", icon: Unplug, action: () => void disconnect() },
          { label: "Remove from the server", icon: Trash2, danger: true, action: () => void remove() },
        ]))} />
      </> : <Button kind="primary" onClick={chooseServer}>Install on a server</Button>}
    </section>
  );
}
