import { CoreError } from "../core/client";
import { hub } from "../core/hub";
import type { ImportSummary } from "../core/types";
import { shellApp } from "../product";
import { core } from "./core";
import { Store } from "./store";

/** What the app around this page can do on this device. Nothing in a browser. */
export interface Here { system: string; shell: boolean; serial: string[]; termius: boolean; usb: "asks" | "system" | null }
export const here = new Store<{ now: Here | null }>({ now: null });
export async function lookHere(): Promise<Here | null> {
  if (shellApp) here.set({ now: await hub<Here>("here").catch(() => here.value.now) });
  return here.value.now;
}

/** The app hands over the database of Termius and the key to it. Both are read here and not kept. */
export async function readTermius(): Promise<ImportSummary> {
  const r = await fetch("/api/here/termius", { method: "POST" });
  if (!r.ok) throw new CoreError("failed", (await r.json().catch(() => null))?.error ?? `The app answered with ${r.status}.`);
  const all = await r.arrayBuffer();
  const length = new DataView(all).getUint32(0, true);
  const head: { key: string; files: [string, number][] } = JSON.parse(new TextDecoder().decode(new Uint8Array(all, 4, length)));
  let at = 4 + length;
  const files = new Map(head.files.map(([name, size]) => [name, new Uint8Array(all.slice(at, (at += size)))]));
  return core.call("importTermius", "personal", head.key, files);
}
