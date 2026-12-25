import type { Session } from "./sessions";
import { core, vault } from "./core";
import { Store } from "./store";

export interface Suggested { command: string; explanation: string; destructive: boolean }

// The name of the native apps. It stays on this device.
const KEY = "claude-api-key";
export const nameOf = (key: string) => (key.startsWith("sk-ant-") ? "Claude" : key.startsWith("sk-") ? "ChatGPT" : null);
/** `open` is the bar over the terminal, and what it is asked for. */
export const assistant = new Store<{ name: string | null; open: "command" | "output" | null }>({ name: null, open: null });

const key = async () => (await core.data<string | null>("local", { name: KEY })) ?? "";
export async function setKey(k: string) {
  await core.data("set_local", { name: KEY, text: k.trim() });
  assistant.set({ name: nameOf(k.trim()) });
}
vault.subscribe(() => {
  if (vault.value.ready) void key().then((k) => assistant.value.name === nameOf(k) || assistant.set({ name: nameOf(k) }), () => {});
});

const context = (s: Session, output: string | null) => ({ os: s.host.icon, shell: null, directory: s.view.value.directory, output });
function screen(s: Session): string {
  const b = s.term.buffer.active;
  return Array.from({ length: s.term.rows }, (_, i) => b.getLine(b.viewportY + i)?.translateToString(true) ?? "").join("\n").trim();
}
export const suggest = async (s: Session, request: string) => core.call<Suggested>("suggestCommand", await key(), request, context(s, null));
/** What is on the screen, or selected there, only goes out with this question. */
export const explain = async (s: Session, question: string) => core.call<string>("explainOutput", await key(), question, context(s, s.term.getSelection() || screen(s)));
