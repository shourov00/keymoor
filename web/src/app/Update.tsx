import { ArrowDownCircle, X } from "lucide-react";
import { useEffect } from "react";
import type { CoreError } from "../core/client";
import { hub } from "../core/hub";
import { product, shellApp } from "../product";
import { Button, IconButton } from "../ui";
import { android } from "./android";
import { Store, useStore } from "./store";

/** A newer version of the app around this page; see core/crates/hub/src/here/update.rs. */
interface Latest { version: string; page: string; file: string; size: number }
interface Answer { current: string; latest: Latest | null; can: boolean }
type Step = "idle" | "downloading" | "restarting" | "android" | "allow";

const update = new Store<{ latest: Latest | null; can: boolean; step: Step; problem: string | null; hidden: string | null }>({ latest: null, can: false, step: "idle", problem: null, hidden: null });
const SIX_HOURS = 6 * 3600 * 1000;

async function look() {
  try {
    const a = await hub<Answer>("here/update");
    update.set({ latest: a.latest, can: a.can });
  } catch {
    // Offline, or GitHub is slow: the next look will tell.
  }
}

async function install() {
  update.set({ step: "downloading", problem: null });
  try {
    const done = await hub<{ restart?: boolean; file?: string }>("here/update", { method: "POST" });
    if (done.restart) return update.set({ step: "restarting" });
    if (!done.file || !android) throw new Error("The app gave no file to install.");
    const said = android.install(done.file);
    if (said === "started") update.set({ step: "android" });
    else if (said === "allow") update.set({ step: "allow" });
    else throw new Error(said);
  } catch (e) {
    update.set({ step: "idle", problem: (e as CoreError | Error).message });
  }
}

const words: Record<Step, (v: string) => string> = {
  idle: (v) => `${product.name} ${v} is out.`,
  downloading: (v) => `Downloading ${product.name} ${v}…`,
  restarting: (v) => `Installing ${product.name} ${v}. It opens again by itself.`,
  android: (v) => `Android is installing ${product.name} ${v}.`,
  allow: () => `Let ${product.name} install apps in the screen that opened, then come back and press Update again.`,
};

/** Only in the Windows, Linux and Android apps: a browser gets the new page with the hub that serves it. */
export function UpdateBar() {
  const { latest, can, step, problem, hidden } = useStore(update, (u) => u);
  useEffect(() => {
    if (!shellApp) return;
    void look();
    const t = setInterval(() => void look(), SIX_HOURS);
    return () => clearInterval(t);
  }, []);
  if (!latest || hidden === latest.version) return null;
  const busy = step === "downloading" || step === "restarting" || step === "android";
  return (
    <div className="updatebar" role="status">
      <ArrowDownCircle size={16} aria-hidden />
      <span className="grow">{problem ?? words[step](latest.version)}</span>
      <a href={latest.page} target="_blank" rel="noreferrer">What’s new</a>
      {can && !busy && <Button kind="primary" onClick={() => void install()}>{shellApp === "android" ? "Update" : "Update and restart"}</Button>}
      {busy && <span className="spin" aria-hidden />}
      {!busy && <IconButton label="Later" icon={X} tight onClick={() => update.set({ hidden: latest.version, step: "idle", problem: null })} />}
    </div>
  );
}
