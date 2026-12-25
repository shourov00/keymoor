import type { Bridge } from "./android";
import { overlay } from "./core";
import { go, place, sessions, tabs } from "./sessions";
import { transfers } from "./transfers";
import { tunnels } from "./tunnels";

/** Android's back button: closes what is on top. False if nothing is, and the app goes to the background. */
export function back(): boolean {
  const menu = document.querySelector<HTMLElement>(".menu:popover-open");
  if (menu) return menu.hidePopover(), true;
  if (overlay.value.palette) return overlay.set({ palette: false }), true;
  const dialog = [...document.querySelectorAll("dialog[open]")].at(-1);
  if (dialog) return dialog.dispatchEvent(new Event("cancel", { cancelable: true })), true;
  const close = document.querySelector<HTMLElement>(".screen:not([hidden]) .inspector-head [aria-label=Close]");
  if (close) return close.click(), true;
  const { view, section } = place.value;
  if (view === "session") return go(section), true;
  if (section !== "hosts") return go("hosts"), true;
  return false;
}

export function startOnAndroid(app: Bridge) {
  (window as { kodescapeBack?: () => boolean }).kodescapeBack = back;
  let told = 0;
  const tell = () => {
    const n = sessions().length + transfers.value.all.filter((t) => ["waiting", "running"].includes(t.state)).length + Object.keys(tunnels.value.running).length;
    if (n !== told) app.open((told = n));
  };
  tabs.subscribe(tell);
  transfers.subscribe(tell);
  tunnels.subscribe(tell);
}
