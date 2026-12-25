import { product, shellApp } from "../product";
import { CoreError } from "./client";

export async function hub<T = null>(path: string, options: { method?: string; body?: unknown } = {}): Promise<T> {
  const { method = options.body === undefined ? "GET" : "POST", body } = options;
  let r: Response;
  try {
    r = await fetch("/api/" + path, { method, headers: body === undefined ? {} : { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
    throw new CoreError("offline", "The hub cannot be reached.");
  }
  const text = await r.text();
  const value = text && r.headers.get("content-type")?.includes("json") ? JSON.parse(text) : null;
  if (r.ok) return value;
  throw new CoreError(r.status === 401 ? "signed_out" : r.status === 403 ? "forbidden" : "failed", value?.error ?? `The hub answered with ${r.status}.`);
}

export interface HubSession { id: string; label: string; created: number; seen: number; this: boolean }

export function browserName(): string {
  const a = navigator.userAgent;
  const name = /Edg\//.test(a) ? "Edge" : /Firefox\//.test(a) ? "Firefox" : /Chrome\//.test(a) ? "Chrome" : /Safari\//.test(a) ? "Safari" : "Browser";
  const system = /iPad/.test(a) || (/Mac/.test(a) && navigator.maxTouchPoints > 1) ? "iPad" : /iPhone/.test(a) ? "iPhone" : /Android/.test(a) ? "Android" : /Mac/.test(a) ? "Mac" : /Windows/.test(a) ? "Windows" : "Linux";
  return `${shellApp ? product.name : name} on ${system}`;
}
export const signIn = (key: string) => hub("session", { body: { key: key.replace(/^.*#key=/, "").trim(), label: browserName() } });

/** Uses the key in the address, if there is one, and removes it from there. */
export async function arrive(): Promise<"in" | "out" | "offline"> {
  const key = location.hash.match(/^#key=(\S+)/)?.[1];
  if (key) history.replaceState(null, "", location.pathname);
  try {
    await hub("session");
    return "in";
  } catch (e) {
    const kind = (e as CoreError).kind;
    if (kind !== "signed_out") return "offline";
    if (!key) return "out";
    return signIn(key).then(() => "in" as const, () => "out" as const);
  }
}
