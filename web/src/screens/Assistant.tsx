import { CornerDownLeft, Sparkles, TriangleAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { assistant, explain, nameOf, setKey, suggest, type Suggested } from "../app/assistant";
import { attempt, copy, report, toast } from "../app/core";
import type { Session } from "../app/sessions";
import { useStore } from "../app/store";
import { Button, IconButton, Input, Spinner } from "../ui";

/** Only what answers use: code in backticks and bold words. */
function Answer({ text }: { text: string }) {
  return (
    <div className="answer">
      {text.split(/\n{2,}/).map((p, i) => <p key={i}>{p.split(/(```[\s\S]*?```|`[^`]+`|\*\*[^*]+\*\*)/).map((x, j) =>
        x.startsWith("```") ? <code key={j} className="code mono">{x.replace(/^```\w*\n?|```$/g, "")}</code>
        : x.startsWith("`") ? <code key={j} className="mono">{x.slice(1, -1)}</code>
        : x.startsWith("**") ? <b key={j}>{x.slice(2, -2)}</b> : x)}</p>)}
    </div>
  );
}
export function AssistantBar({ s }: { s: Session }) {
  const { name, open } = useStore(assistant, (a) => a);
  const [text, set] = useState("");
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<Suggested | string | null>(null);
  const asked = useRef(0);
  useEffect(() => { setFound(null); return () => void asked.current++; }, [open, s]);
  if (!open) return null;
  const explains = open === "output";
  const close = () => { assistant.set({ open: null }); s.focus(); };
  const ask = async () => {
    if (busy || (!explains && !text.trim())) return;
    const n = ++asked.current;
    setBusy(true);
    setFound(null);
    try {
      const answer = await (explains ? explain(s, text.trim() || "What does this mean, and what should I do?") : suggest(s, text.trim()));
      if (n === asked.current) setFound(answer);
    } catch (e) {
      report(e);
    }
    setBusy(false);
  };
  return (
    <form className="assistant" aria-label="Assistant" onSubmit={(e) => { e.preventDefault(); void ask(); }} onKeyDown={(e) => e.key === "Escape" && close()}>
      <div className="row">
        <Sparkles size={17} className="faint" aria-hidden />
        <Input className="grow" value={text} onChange={set} autoFocus aria-label={explains ? "Question" : "What to do"} placeholder={explains ? "What do you want to know about this output?" : "Describe what you want to do"} />
        {busy ? <Spinner /> : <IconButton label="Ask" icon={CornerDownLeft} type="submit" />}
        <IconButton label="Close" icon={X} onClick={close} />
      </div>
      {explains && <p className="small faint">The visible text, or what is selected, is sent to {name} with your question.</p>}
      {typeof found === "string" && <Answer text={found} />}
      {found && typeof found === "object" && <>
        <code className="code mono">{found.command}</code>
        <p className="small soft">{found.explanation}</p>
        {found.destructive && <p className="note warn small"><TriangleAlert size={16} aria-hidden />This can delete or overwrite something. Read it before running it.</p>}
        <div className="row"><span className="grow" /><Button onClick={() => void copy(found.command)}>Copy</Button><Button kind="primary" onClick={() => { assistant.set({ open: null }); s.insert(found.command, false); }}>Insert</Button></div>
      </>}
    </form>
  );
}

export function AssistantSettings() {
  const name = useStore(assistant, (a) => a.name);
  const [key, set] = useState("");
  const now = nameOf(key.trim());
  const keep = (k: string, said: string) => void attempt(setKey(k).then(() => (set(""), toast(said, { kind: "ok" }))));
  return (
    <>
      <p className="small soft">Writes commands from a description and explains output. It uses your own key from Anthropic (Claude) or OpenAI (ChatGPT), and they bill you directly. Your description, the system of the host and the current folder are sent; the text on the screen only when you ask about it.</p>
      {name ? <div className="row"><span className="grow">{name} is ready. Open it from the menu of a terminal.</span><Button kind="danger" tight onClick={() => keep("", "Key removed")}>Remove key</Button></div> : (
        <form className="col" style={{ gap: 10 }} onSubmit={(e) => { e.preventDefault(); if (now) keep(key, `${now} is ready`); }}>
          <Input label="Anthropic or OpenAI API key" value={key} onChange={set} secret autoComplete="off" error={key && !now ? "Keys from Anthropic start with “sk-ant-”, keys from OpenAI with “sk-”." : null} hint="It is kept encrypted on this device." />
          <div className="row wrap"><Button type="submit" disabled={!now}>{now ? `Use ${now}` : "Save"}</Button><a className="link small" href="https://platform.claude.com" target="_blank" rel="noopener">Get a key from Anthropic</a><a className="link small" href="https://platform.openai.com/api-keys" target="_blank" rel="noopener">Get a key from OpenAI</a></div>
        </form>
      )}
    </>
  );
}
