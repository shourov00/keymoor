import { KeyRound, ShieldAlert, ShieldCheck } from "lucide-react";
import { useState, type ReactNode } from "react";
import type { Question } from "../core/types";
import { Button, Dialog, Input, Switch } from "../ui";
import { bytes, overlay } from "./core";
import { useStore } from "./store";

type P<K extends Question["ask"]> = { q: Extract<Question, { ask: K }>; done: (a: unknown) => void };

function Form({ children, foot, onSubmit }: { children: ReactNode; foot: ReactNode; onSubmit: () => void }) {
  return (
    <form className="ask" onSubmit={(e) => { e.preventDefault(); onSubmit(); }}>
      <div className="col" style={{ gap: 14 }}>{children}</div>
      <div className="row wrap" style={{ justifyContent: "flex-end" }}>{foot}</div>
    </form>
  );
}
function HostKey({ q: { info }, done }: P<"host_key">) {
  const changed = info.status.type === "changed" ? info.status.known_fingerprints : null;
  const [sure, set] = useState(false);
  const where = info.port === 22 ? info.address : `${info.address}:${info.port}`;
  return (
    <Form onSubmit={() => (!changed || sure) && done(true)} foot={<>
      <Button onClick={() => done(false)}>Cancel</Button>
      <Button type="submit" kind={changed ? "primary danger" : "primary"} disabled={!!changed && !sure} autoFocus={!changed}>{changed ? "Replace and connect" : "Trust and connect"}</Button>
    </>}>
      <div className="row" style={{ alignItems: "flex-start" }}>
        {changed ? <ShieldAlert className="bad" size={22} /> : <ShieldCheck size={22} color="var(--accent)" />}
        <div className="col">
          <h2>{changed ? "This server’s identity has changed" : "First connection to this server"}</h2>
          <p className="soft">
            {changed
              ? <>{where} shows a different key than before. That happens when a server is reinstalled. It also happens when somebody is intercepting the connection. Find out which before you go on.</>
              : <>Nothing is known about {where} yet. Compare its fingerprint if you can; it will be checked at every later connection.</>}
          </p>
        </div>
      </div>
      <Fingerprint label={`${changed ? "New: " : ""}${info.algorithm}`} text={info.fingerprint} />
      {changed?.map((f) => <Fingerprint key={f} label="Known until now" text={f} />)}
      {changed && <Switch label="I know why the key changed" value={sure} onChange={set} />}
    </Form>
  );
}
export const Fingerprint = ({ label, text }: { label: string; text: string }) => (
  <div className="fingerprint">
    <span className="label">{label}</span>
    <code className="mono">{text}</code>
  </div>
);
function Username({ q, done }: P<"username">) {
  const [name, set] = useState("");
  return (
    <Form onSubmit={() => name && done(name)} foot={<><Button onClick={() => done(null)}>Cancel</Button><Button type="submit" kind="primary" disabled={!name}>Continue</Button></>}>
      <h2>Log in to {q.host}</h2>
      <Input label="Username" value={name} onChange={set} autoFocus mono />
    </Form>
  );
}
function Secret({ title, label, failed, wrong, done }: { title: string; label: string; failed: boolean; wrong: string; done: (a: unknown) => void }) {
  const [text, set] = useState("");
  const [save, setSave] = useState(true);
  return (
    <Form onSubmit={() => done({ text, save })} foot={<><Button onClick={() => done(null)}>Cancel</Button><Button type="submit" kind="primary">Continue</Button></>}>
      <h2>{title}</h2>
      <Input label={label} value={text} onChange={set} secret autoFocus error={failed && !text ? wrong : null} />
      <Switch label="Save it in the vault" value={save} onChange={setSave} />
    </Form>
  );
}
function Questions({ q, done }: P<"questions">) {
  const [answers, set] = useState(q.prompts.map(() => ""));
  return (
    <Form onSubmit={() => done(answers)} foot={<><Button onClick={() => done(null)}>Cancel</Button><Button type="submit" kind="primary">Continue</Button></>}>
      <h2>{q.name || "The server asks"}</h2>
      {q.instructions && <p className="soft" style={{ whiteSpace: "pre-wrap" }}>{q.instructions}</p>}
      {q.prompts.map((p, i) => (
        <Input key={i} label={p.text.trim().replace(/:$/, "")} value={answers[i]} onChange={(v) => set(answers.with(i, v))} secret={!p.echo} autoFocus={!i} autoComplete="one-time-code" />
      ))}
    </Form>
  );
}
function Conflict({ q: { info }, done }: P<"conflict">) {
  const [all, set] = useState(false);
  const choose = (choice: string) => done({ choice, for_all: all });
  const line = (label: string, size: number, at: number | null) => (
    <div className="row small"><span className="soft" style={{ width: 76 }}>{label}</span><span className="num">{bytes(size)}</span><span className="faint num">{at ? new Date(at * 1000).toLocaleString() : ""}</span></div>
  );
  return (
    <Form onSubmit={() => choose("overwrite")} foot={<>
      <Button onClick={() => choose("skip")}>Skip</Button>
      <Button onClick={() => choose("keep_both")}>Keep both</Button>
      <Button type="submit" kind="primary">Replace</Button>
    </>}>
      <h2>There already is a “{info.path.split("/").pop()}”</h2>
      <div className="col">{line("New", info.source_size, info.source_modified)}{line("Existing", info.existing_size, info.existing_modified)}</div>
      <Switch label="Do the same for all others" value={all} onChange={set} />
    </Form>
  );
}
function Pin({ q, done }: P<"pin">) {
  const [pin, set] = useState("");
  return (
    <Form onSubmit={() => pin && done(pin)} foot={<><Button onClick={() => done(null)}>Cancel</Button><Button type="submit" kind="primary" disabled={!pin}>Continue</Button></>}>
      <h2>PIN of your security key</h2>
      <Input label="PIN" value={pin} onChange={set} secret autoFocus error={q.wrong && !pin ? "This PIN is wrong. The key locks itself after a few wrong ones." : null} />
    </Form>
  );
}
const Touch = ({ done }: P<"touch">) => (
  <Form onSubmit={() => {}} foot={<Button onClick={() => done(null)}>Cancel</Button>}>
    <div className="row"><KeyRound size={22} color="var(--accent)" /><div className="col"><h2>Touch your security key</h2><p className="soft">Plug it in first if it is not there yet.</p></div></div>
  </Form>
);
export function Ask({ question: q, done }: { question: Question; done: (a: unknown) => void }) {
  switch (q.ask) {
    case "host_key": return <HostKey {...{ q, done }} />;
    case "username": return <Username {...{ q, done }} />;
    case "password": return <Secret title={`Password for ${q.user} on ${q.host}`} label="Password" failed={q.failed} wrong="The server did not accept this password." done={done} />;
    case "passphrase": return <Secret title={`Unlock the key “${q.key}”`} label="Passphrase" failed={q.failed} wrong="This passphrase does not open the key." done={done} />;
    case "questions": return <Questions {...{ q, done }} />;
    case "pin": return <Pin {...{ q, done }} />;
    case "touch": return <Touch {...{ q, done }} />;
    case "security_key": return null;
    case "conflict": return <Conflict {...{ q, done }} />;
  }
}
export function AskDialog() {
  const a = useStore(overlay, (o) => o.asked[0]);
  return a ? <Dialog key={JSON.stringify(a.question)} title={a.about ?? "Connecting"} onClose={() => a.done(null)}><Ask question={a.question} done={a.done} /></Dialog> : null;
}
