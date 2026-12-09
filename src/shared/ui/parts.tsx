import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import type { CommandError } from "../bindings";
import { en } from "../i18n/en";
import type { Seg } from "./Dial";

/** What stands under the dial: the choice, the facts and the next step. */
export function Under({ children, main, alert }: { children: ReactNode; main?: boolean; alert?: boolean }) {
  // On screens without a sheet, this is the page itself.
  return main ? (
    <main className="under" role={alert ? "alert" : undefined}>
      {children}
    </main>
  ) : (
    <div className="under">{children}</div>
  );
}

/** The glass sheet beside the dial; everything to read is here. */
export function Sheet({
  title,
  sub,
  aside,
  busy,
  children,
}: {
  title: string;
  sub?: ReactNode;
  aside?: ReactNode;
  busy?: boolean;
  children: ReactNode;
}) {
  return (
    <main className="sheet glass" aria-busy={busy || undefined}>
      <div className="sh">
        <div>
          <h1>{title}</h1>
          {sub && <p className="num">{sub}</p>}
        </div>
        {aside}
      </div>
      {children}
    </main>
  );
}

/** A heading inside the sheet's list, with a count or a remark. */
export function Group({ title, note }: { title: string; note?: ReactNode }) {
  return (
    <h2 className="grp">
      {title}
      {note !== undefined && <span className="num">{note}</span>}
    </h2>
  );
}

export function Dot({ color }: { color: Seg }) {
  return <i className={color === "dim" ? "dot q" : `dot c-${color}`} aria-hidden="true" />;
}

export interface Fact {
  text: string;
  color?: Extract<Seg, "ember" | "red" | "ok">;
}

/** At most three short facts under the dial. */
export function Facts({ facts }: { facts: Fact[] }) {
  if (facts.length === 0) return null;
  return (
    <ul className="facts num">
      {facts.map((fact) => (
        <li key={fact.text} className={fact.color ? `c-${fact.color}` : undefined}>
          {fact.text}
        </li>
      ))}
    </ul>
  );
}

export function Switch({
  on,
  label,
  labelledBy,
  disabled,
  onChange,
}: {
  on: boolean;
  label?: string;
  labelledBy?: string;
  disabled?: boolean;
  onChange: (on: boolean) => void;
}) {
  return <button className="sw end" role="switch" aria-checked={on} aria-label={label} aria-labelledby={labelledBy} disabled={disabled} onClick={() => onChange(!on)} />;
}

/** A choice between a few named options; the arrow keys move it. */
export function Segmented<T extends string>({
  label,
  value,
  options,
  small,
  onChange,
}: {
  label: string;
  /** The smaller size, inside a row. */
  small?: boolean;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const delta = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (delta === 0) return;
    event.preventDefault();
    const index = options.findIndex((o) => o.value === value);
    const next = options[(index + delta + options.length) % options.length];
    if (!next) return;
    onChange(next.value);
    event.currentTarget.querySelectorAll<HTMLButtonElement>("button")[options.indexOf(next)]?.focus();
  };
  return (
    <div className={small ? "seg glass sm" : "seg glass"} role="radiogroup" aria-label={label} onKeyDown={onKey}>
      {options.map((option) => (
        <button key={option.value} role="radio" aria-checked={option.value === value} tabIndex={option.value === value ? 0 : -1} onClick={() => onChange(option.value)}>
          {option.label}
        </button>
      ))}
    </div>
  );
}

/** The engine's own error text, for support; the title stays plain English. */
export function errorText(error: CommandError): string {
  switch (error.kind) {
    case "task_running":
      return en.errors.taskRunning;
    case "internal":
      return `${en.errors.internal} ${error.message}`;
    case "no_scan":
      return en.scan.failedTitle;
    case "update":
      return "message" in error.error && error.error.message ? error.error.message : error.error.reason;
    case "scan":
    case "measure":
    case "apply":
    case "restart":
      return JSON.stringify(error.error);
  }
}

/** An error inside a sheet: what happened, the engine's text, and one way on. */
export function ErrorFlag({ error, action }: { error: CommandError; action?: ReactNode }) {
  return (
    <div className="flag" role="alert">
      <b>{en.errors.title}</b>
      <p className="mono">{errorText(error)}</p>
      {action}
    </div>
  );
}

/** 07 §6: skeleton lines only when an answer takes longer than 250 ms. */
export function Loading({ label }: { label: string }) {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setShown(true), 250);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div className="loading" aria-busy="true" aria-label={label}>
      {shown && (
        <>
          <div className="skel w70" />
          <div className="skel" />
          <div className="skel w45" />
        </>
      )}
    </div>
  );
}
