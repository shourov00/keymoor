// Loaded only when a file is opened.
import { indentWithTab } from "@codemirror/commands";
import { HighlightStyle, LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";
import { basicSetup } from "codemirror";
import { useEffect, useRef } from "react";

const look = EditorView.theme({
  "&": { height: "100%", fontSize: "var(--type-small)", backgroundColor: "var(--field)", color: "var(--text)" },
  ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "1.55" },
  ".cm-content": { caretColor: "var(--accent)" },
  ".cm-cursor": { borderLeftColor: "var(--accent)", borderLeftWidth: "2px" },
  ".cm-gutters": { backgroundColor: "var(--field)", color: "var(--text-faint)", border: "0" },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "color-mix(in srgb, var(--accent) 7%, transparent)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": { backgroundColor: "color-mix(in srgb, var(--accent) 28%, transparent)" },
  "&.cm-focused": { outline: "none" },
  ".cm-panels": { backgroundColor: "var(--raised)", color: "var(--text)", borderColor: "var(--line)" },
  ".cm-textfield": { backgroundColor: "var(--field)", border: "1px solid var(--line-strong)", borderRadius: "6px", padding: "4px 8px" },
  ".cm-button": { backgroundImage: "none", backgroundColor: "var(--hover)", border: "0", borderRadius: "6px", padding: "4px 8px" },
  ".cm-tooltip": { backgroundColor: "var(--raised)", border: "1px solid var(--line)", borderRadius: "6px" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { backgroundColor: "var(--accent-soft)", color: "var(--accent)" },
});
const colors = HighlightStyle.define([
  { tag: [t.keyword, t.operatorKeyword, t.modifier], color: "var(--tag-purple)" },
  { tag: [t.string, t.special(t.string)], color: "var(--tag-green)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--tag-orange)" },
  { tag: [t.propertyName, t.attributeName, t.definition(t.variableName)], color: "var(--tag-blue)" },
  { tag: [t.function(t.variableName), t.labelName, t.tagName, t.heading], color: "var(--accent)" },
  { tag: [t.typeName, t.className, t.namespace], color: "var(--tag-yellow)" },
  { tag: [t.comment, t.meta], color: "var(--text-faint)" },
  { tag: t.invalid, color: "var(--bad)" },
]);

export default function CodeEditor({ name, text, onChange, onSave }: { name: string; text: string; onChange: (t: string) => void; onSave: () => void }) {
  const place = useRef<HTMLDivElement>(null);
  const save = useRef(onSave);
  save.current = onSave;
  useEffect(() => {
    const language = new Compartment();
    const view = new EditorView({
      parent: place.current!,
      state: EditorState.create({
        doc: text,
        extensions: [
          keymap.of([{ key: "Mod-s", run: () => (save.current(), true), preventDefault: true }, indentWithTab]), basicSetup, look, syntaxHighlighting(colors), language.of([]),
          EditorView.updateListener.of((u) => u.docChanged && onChange(u.state.doc.toString())), EditorView.contentAttributes.of({ "aria-label": name }),
        ],
      }),
    });
    const known = LanguageDescription.matchFilename(languages, name) ?? (/^#!.*\b(ba|z|)sh\b/.test(text) || /^\.(bash|zsh|profile)/.test(name) ? LanguageDescription.matchLanguageName(languages, "shell") : /\.(conf|cnf|ini|service|env)$/.test(name) ? LanguageDescription.matchLanguageName(languages, "properties") : null);
    void known?.load().then((l) => view.dispatch({ effects: language.reconfigure(l) }));
    view.focus();
    return () => view.destroy();
  }, []);
  return <div ref={place} className="editor" />;
}
