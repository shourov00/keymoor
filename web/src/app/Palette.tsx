import { Braces, Command, KeyRound, Server, SquareTerminal, type LucideIcon } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { editHost } from "../screens/HostEditor";
import { runSnippet } from "../screens/Snippets";
import { newKey } from "../screens/Keys";
import { overlay, title, useItems } from "./core";
import { here } from "./here";
import { activeSession, connect, connectTo, go, parseAddress, sessions, shortcuts, shortcutText, showSession, type Section } from "./sessions";

interface Entry { icon: LucideIcon; label: string; sub?: string; kind: string; key?: string; run: () => void }

/** Every word must appear; matches at the start of a word count more. */
export function score(query: string, text: string): number {
  const t = text.toLowerCase();
  let n = 1;
  for (const w of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    const at = t.indexOf(w);
    if (at < 0) return 0;
    n += at === 0 ? 4 : /\W/.test(t[at - 1]) ? 2 : 1;
  }
  return n;
}

export function Palette() {
  const [query, set] = useState("");
  const [at, move] = useState(0);
  const ref = useRef<HTMLDialogElement>(null);
  const hosts = useItems("host");
  const snippets = useItems("snippet");
  const session = activeSession();
  const close = () => overlay.set({ palette: false });
  useLayoutEffect(() => {
    ref.current!.showModal();
    return () => session?.focus();
  }, []);
  const found = useMemo(() => {
    const all: Entry[] = [
      ...sessions().map((s) => ({ icon: SquareTerminal, label: s.name, sub: s.view.value.running || s.view.value.directory || "", kind: "Open", run: () => showSession(s) })),
      ...(here.value.now?.shell ? [{ icon: SquareTerminal, label: "Terminal on this computer", kind: "Open", run: () => connect(null) }] : []),
      ...hosts.map((h) => ({ icon: Server, label: title(h.value), sub: [h.value.username, h.value.address].filter(Boolean).join("@"), kind: "Connect", run: () => connect(h.id) })),
      ...snippets.map((s) => ({ icon: Braces, label: s.value.label, sub: s.value.script.split("\n")[0], kind: session ? "Run here" : "Run", run: () => runSnippet(s) })),
      ...shortcuts.slice(1).filter((s) => !s.needsSession || session).map((s) => ({ icon: Command, label: s.name, kind: "Action", key: shortcutText(s), run: s.run })),
      { icon: Server, label: "New host", kind: "Action", run: () => (go("hosts"), editHost(null)) },
      { icon: KeyRound, label: "New key", kind: "Action", run: () => (go("keys"), newKey()) },
      ...["Hosts", "Dashboard", "Monitor", "SFTP", ...(here.value.now ? ["Forwarding"] : []), "Snippets", "Keys", "Logs", "Settings"].map((n) => ({ icon: Command, label: n, kind: "Go to", run: () => go(n === "SFTP" ? "files" : n.toLowerCase() as Section) })),
    ];
    const list = all.map((e) => ({ e, n: score(query, `${e.label} ${e.sub ?? ""}`) + (score(query, e.label) ? 1 : 0) })).filter((x) => x.n > 1);
    if (query) list.sort((a, b) => b.n - a.n);
    const best = list.slice(0, 40).map((x) => x.e);
    if (parseAddress(query) && !hosts.some((h) => h.value.address === query)) best.unshift({ icon: SquareTerminal, label: `Connect to ${query.trim()}`, kind: "Connect", run: () => void connectTo(query) });
    return best;
  }, [query, hosts, snippets]);
  useEffect(() => { ref.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" }); }, [at]);
  const run = (e?: Entry) => {
    if (!e) return;
    close();
    // After the dialog has given the focus back.
    setTimeout(e.run);
  };
  return (
    <dialog ref={ref} className="palette" aria-label="Search everything" onCancel={(e) => { e.preventDefault(); close(); }} onClick={(e) => e.target === ref.current && close()}>
      <input className="palette-input" value={query} placeholder="Host, user@address, snippet or action" aria-label="Search" role="combobox" aria-expanded aria-controls="found" autoCapitalize="off" autoCorrect="off" spellCheck={false}
        onChange={(e) => { set(e.target.value); move(0); }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") move((at + 1) % Math.max(1, found.length));
          else if (e.key === "ArrowUp") move((at - 1 + found.length) % Math.max(1, found.length));
          else if (e.key === "Enter") run(found[at]);
          else return;
          e.preventDefault();
        }} />
      <div id="found" role="listbox" className="palette-list">
        {found.map((e, i) => (
          <button key={i} type="button" role="option" aria-selected={i === at} className="item" onPointerMove={() => i !== at && move(i)} onClick={() => run(e)}>
            <e.icon size={17} className="faint" aria-hidden />
            <span className="cut">{e.label}</span>
            <span className="grow cut mono faint">{e.sub}</span>
            {e.key ? <kbd>{e.key}</kbd> : <span className="small faint">{e.kind}</span>}
          </button>
        ))}
        {!found.length && <p className="faint" style={{ padding: 16 }}>Nothing found. Type user@address to connect to a new server.</p>}
      </div>
    </dialog>
  );
}
