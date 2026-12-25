import { Eye, EyeOff, Search, X, type LucideIcon } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode, type Ref } from "react";
import { createPortal } from "react-dom";

type ButtonProps = ComponentProps<"button"> & { kind?: "primary" | "quiet" | "danger" | "primary danger"; tight?: boolean; icon?: LucideIcon };
export function Button({ kind, tight, icon: Icon, className, children, type = "button", ...p }: ButtonProps) {
  return (
    <button type={type} className={["btn", kind, tight && "tight", !children && "icon", className].filter(Boolean).join(" ")} {...p}>
      {Icon && <Icon size={16} aria-hidden />}
      {children}
    </button>
  );
}
/** A button with only a picture; the label is for tooltips and screen readers. */
export function IconButton({ label, ...p }: ButtonProps & { label: string; icon: LucideIcon }) {
  return <Button kind="quiet" aria-label={label} title={label} {...p} />;
}

interface FieldProps { label?: string; hint?: ReactNode; error?: string | null }
type InputProps = Omit<ComponentProps<"input">, "onChange" | "value"> & FieldProps & { value: string; onChange: (v: string) => void; mono?: boolean; secret?: boolean };
export function Input({ label, hint, error, value, onChange, mono, secret, className, id, ...p }: InputProps) {
  const own = useId();
  const [shown, show] = useState(false);
  const input = (
    <input
      id={id ?? own}
      className={["input", mono && "mono", className].filter(Boolean).join(" ")}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      type={secret && !shown ? "password" : "text"}
      aria-invalid={!!error || undefined}
      aria-describedby={hint || error ? own + "h" : undefined}
      autoCapitalize="off"
      autoCorrect="off"
      spellCheck={false}
      autoComplete={secret ? "new-password" : "off"}
      {...p}
    />
  );
  const box = secret ? (
    <div className="with-button">
      {input}
      <IconButton label={shown ? "Hide" : "Show"} icon={shown ? EyeOff : Eye} onClick={() => show(!shown)} />
    </div>
  ) : (
    input
  );
  return label || hint || error ? <Field {...{ label, hint, error }} id={id ?? own} hintId={own + "h"}>{box}</Field> : box;
}
export function Field({ label, hint, error, id, hintId, children }: FieldProps & { id?: string; hintId?: string; children: ReactNode }) {
  return (
    <div className="field">
      {label && <label htmlFor={id}>{label}</label>}
      {children}
      {(error || hint) && <div id={hintId} className={error ? "hint bad" : "hint"}>{error || hint}</div>}
    </div>
  );
}
export function TextArea({ label, hint, error, value, onChange, mono, ...p }: Omit<ComponentProps<"textarea">, "onChange"> & FieldProps & { value: string; onChange: (v: string) => void; mono?: boolean }) {
  const id = useId();
  return (
    <Field {...{ label, hint, error }} id={id} hintId={id + "h"}>
      <textarea id={id} className={"input" + (mono ? " mono" : "")} value={value} onChange={(e) => onChange(e.target.value)} spellCheck={!mono} autoCapitalize={mono ? "off" : undefined} {...p} />
    </Field>
  );
}
export type Choice = [value: string, label: string];
export function Select({ label, hint, value, onChange, options, ...p }: Omit<ComponentProps<"select">, "onChange"> & FieldProps & { value: string; onChange: (v: string) => void; options: (Choice | { group: string; options: Choice[] })[] }) {
  const id = useId();
  const option = ([v, l]: Choice) => <option key={v} value={v}>{l}</option>;
  const select = (
    <select id={id} className="input" value={value} onChange={(e) => onChange(e.target.value)} {...p}>
      {options.map((o) => (Array.isArray(o) ? option(o) : <optgroup key={o.group} label={o.group}>{o.options.map(option)}</optgroup>))}
    </select>
  );
  return label || hint ? <Field {...{ label, hint }} id={id}>{select}</Field> : select;
}
/** `bare` shows only the switch; the label is for screen readers. */
export function Switch({ label, hint, value, onChange, disabled, bare }: { label: string; hint?: ReactNode; value: boolean; onChange: (v: boolean) => void; disabled?: boolean; bare?: boolean }) {
  const box = <input type="checkbox" role="switch" aria-label={bare ? label : undefined} checked={value} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />;
  if (bare) return box;
  return (
    <label className="switch">
      <span className="grow">
        {label}
        {hint && <span className="small faint">{hint}</span>}
      </span>
      {box}
    </label>
  );
}
export function Segments<T extends string>({ label, value, onChange, options }: { label: string; value: T; onChange: (v: T) => void; options: { value: T; label?: string; icon?: LucideIcon; name?: string }[] }) {
  return (
    <div className="segments" role="radiogroup" aria-label={label}>
      {options.map(({ value: v, label: text, icon: Icon, name }) => (
        <button key={v} type="button" role="radio" aria-checked={v === value} aria-label={name} title={name} onClick={() => onChange(v)}>
          {Icon && <Icon size={16} aria-hidden />}
          {text}
        </button>
      ))}
    </div>
  );
}
export function SearchField({ value, onChange, placeholder, ref, className, ...p }: Omit<ComponentProps<"input">, "onChange" | "value" | "ref"> & { value: string; onChange: (v: string) => void; ref?: Ref<HTMLInputElement> }) {
  return (
    <div className={"search " + (className ?? "grow")}>
      <Search size={16} aria-hidden />
      <input ref={ref} className="input" type="text" value={value} placeholder={placeholder} aria-label={placeholder} onChange={(e) => onChange(e.target.value)} autoCapitalize="off" autoCorrect="off" spellCheck={false} autoComplete="off" {...p} />
    </div>
  );
}

export function Dialog({ title, onClose, children, foot, wide, onSubmit }: { title: string; onClose: () => void; children: ReactNode; foot?: ReactNode; wide?: boolean; onSubmit?: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const d = ref.current!;
    if (!d.open) d.showModal();
    // The first field, not the close button.
    (d.querySelector<HTMLElement>("[autofocus], .dialog-body :is(input, textarea, select)") ?? d.querySelector<HTMLElement>(".dialog-foot .primary"))?.focus();
    return () => d.close();
  }, []);
  const inner = (
    <>
      <div className="dialog-body">{children}</div>
      {foot && <div className="dialog-foot">{foot}</div>}
    </>
  );
  return (
    <dialog ref={ref} className={wide ? "wide" : ""} aria-label={title} onCancel={(e) => { if (e.target === e.currentTarget) { e.preventDefault(); onClose(); } }}>
      <div className="dialog-head">
        <h2>{title}</h2>
        <IconButton label="Close" icon={X} onClick={onClose} />
      </div>
      {onSubmit ? (
        <form style={{ display: "contents" }} onSubmit={(e) => { e.preventDefault(); onSubmit(); }}>{inner}</form>
      ) : inner}
    </dialog>
  );
}

export type MenuItem = null | { title: string } | { label: string; icon?: LucideIcon; action: () => void; danger?: boolean; disabled?: boolean; key?: string };
export interface MenuAt { x: number; y: number; width?: number; items: MenuItem[] }
/** Opens below the pressed button, or at the pointer for a right click. */
export function menuAt(e: { currentTarget: EventTarget; clientX: number; clientY: number; type: string }, items: MenuItem[]): MenuAt {
  if (e.type === "contextmenu") return { x: e.clientX, y: e.clientY, items };
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  return { x: r.left, y: r.bottom + 4, width: r.width, items };
}
export function Menu({ at, onClose }: { at: MenuAt; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    const m = ref.current!;
    const back = document.activeElement as HTMLElement | null;
    m.showPopover();
    const { width: w, height: h } = m.getBoundingClientRect();
    const [W, H] = [innerWidth, innerHeight];
    m.style.left = Math.max(8, at.x + w > W - 8 ? Math.min(at.x + (at.width ?? 0), W - 8) - w : at.x) + "px";
    m.style.top = Math.max(8, at.y + h > H - 8 ? H - 8 - h : at.y) + "px";
    m.style.maxHeight = H - 16 + "px";
    m.querySelector<HTMLElement>("button:not([disabled])")?.focus();
    const toggled = (e: Event) => (e as ToggleEvent).newState === "closed" && close.current();
    m.addEventListener("toggle", toggled);
    return () => {
      m.removeEventListener("toggle", toggled);
      if (m.contains(document.activeElement) || document.activeElement === document.body) back?.focus();
    };
  }, [at]);
  const move = (by: number) => {
    const all = [...ref.current!.querySelectorAll<HTMLElement>("button:not([disabled])")];
    all[(all.indexOf(document.activeElement as HTMLElement) + by + all.length) % all.length]?.focus();
  };
  // Outside an open dialog it would show, but not react.
  return createPortal(
    <div ref={ref} popover="auto" role="menu" className="menu" onContextMenu={(e) => e.preventDefault()}
      onKeyDown={(e) => { if (e.key === "ArrowDown") move(1); else if (e.key === "ArrowUp") move(-1); else return; e.preventDefault(); }}>
      {at.items.map((i, n) =>
        i === null ? <hr key={n} /> : "title" in i ? <div key={n} className="label">{i.title}</div> : (
          <button key={n} type="button" role="menuitem" disabled={i.disabled} className={i.danger ? "danger" : ""} onClick={() => { onClose(); i.action(); }}>
            {i.icon && <i.icon size={16} aria-hidden />}
            <span className="grow cut">{i.label}</span>
            {i.key && <kbd>{i.key}</kbd>}
          </button>
        ))}
    </div>,
    [...document.querySelectorAll("dialog:modal")].at(-1) ?? document.body,
  );
}

export const Spinner = ({ label = "Working" }: { label?: string }) => <span className="spin" role="status" aria-label={label} />;
export function Empty({ icon: Icon, title, children, action }: { icon: LucideIcon; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <Icon size={32} strokeWidth={1.5} aria-hidden />
      <h2>{title}</h2>
      {children && <p>{children}</p>}
      {action && <div className="row wrap" style={{ justifyContent: "center" }}>{action}</div>}
    </div>
  );
}
export function useMedia(query: string): boolean {
  const [on, set] = useState(() => matchMedia(query).matches);
  useEffect(() => {
    const m = matchMedia(query);
    const f = () => set(m.matches);
    f();
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, [query]);
  return on;
}
