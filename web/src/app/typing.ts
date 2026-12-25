import type { Terminal } from "@xterm/xterm";

/** Android's keyboards do not tell which key was pressed. They change the text of the field, and they change it again
 *  when they correct a word. xterm looks at the field a moment later and repeats letters when somebody types fast, so
 *  here each change is sent as it happens: what is gone as backspaces, then what is new. */
export function typeOnAndroid(term: Terminal): void {
  const field = term.textarea, around = term.element;
  if (!field || !around) return;
  let sent = "";
  const forget = () => { field.value = sent = ""; };
  const changed = () => {
    const now = field.value;
    let same = 0;
    while (same < sent.length && same < now.length && sent[same] === now[same]) same++;
    const gone = [...sent.slice(same)].length;
    sent = now;
    const data = "\x7f".repeat(gone) + now.slice(same).replace(/\n/g, "\r");
    if (data) term.input(data);
    if (/\n$/.test(now)) forget();
  };
  around.addEventListener("input", (e) => { if (e.target === field) e.stopPropagation(), changed(); }, true);
  for (const kind of ["compositionstart", "compositionupdate", "compositionend"]) around.addEventListener(kind, (e) => e.stopPropagation(), true);
  around.addEventListener("keydown", (e) => {
    // 229: no key, only a changed text. The others are real keys, after which the word before is over.
    if (e.keyCode === 229) e.stopPropagation();
    else forget();
  }, true);
  field.addEventListener("blur", forget);
}
