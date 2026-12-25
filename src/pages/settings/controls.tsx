// Small building blocks shared by the settings sections.

import { useEffect, useState, type ReactNode } from "react";
import { command } from "../../api";
import type { Command, Settings, Snapshot, Tab } from "../../types";

export interface SectionProps {
  snapshot: Snapshot;
  tab: Tab;
  settings: Settings;
  defaultDownloadDir: string | null;
  patch: (patch: Partial<Settings>) => void;
  send: (command: Command) => Promise<unknown>;
  onError: (message: string) => void;
}

export function makeSend(onError: (message: string) => void) {
  return (c: Command) => command(c).catch((e) => onError(String(e)));
}

export function Group({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="settings-group">
      {title && <h2>{title}</h2>}
      <div className="card">{children}</div>
    </section>
  );
}

export function Row({
  label,
  detail,
  children,
  block,
}: {
  label: ReactNode;
  detail?: ReactNode;
  children?: ReactNode;
  block?: boolean;
}) {
  return (
    <div className={`setting${block ? " block" : ""}`}>
      <div className="setting-text">
        <span>{label}</span>
        {detail && <small>{detail}</small>}
      </div>
      {children}
    </div>
  );
}

export function Toggle({
  label,
  detail,
  checked,
  onChange,
}: {
  label: string;
  detail?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="setting">
      <div className="setting-text">
        <span>{label}</span>
        {detail && <small>{detail}</small>}
      </div>
      <input
        type="checkbox"
        role="switch"
        className="switch"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
      />
    </label>
  );
}

export function Select<T extends string>({
  label,
  detail,
  value,
  options,
  onChange,
  disabled,
}: {
  label: string;
  detail?: ReactNode;
  value: T;
  options: [T, string][];
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  return (
    <label className="setting">
      <div className="setting-text">
        <span>{label}</span>
        {detail && <small>{detail}</small>}
      </div>
      <select
        className="text-input"
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value as T)}
      >
        {options.map(([v, text]) => (
          <option key={v} value={v}>
            {text}
          </option>
        ))}
      </select>
    </label>
  );
}

/** A field that saves when Enter is pressed or it loses focus. */
export function TextSetting({
  label,
  value,
  placeholder,
  onSave,
}: {
  label: string;
  value: string;
  placeholder?: string;
  onSave: (value: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const save = () => {
    if (draft.trim() !== value) onSave(draft.trim());
  };
  return (
    <label className="setting">
      <div className="setting-text">
        <span>{label}</span>
      </div>
      <input
        className="text-input wide"
        value={draft}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => {
          if (e.key === "Enter") save();
          if (e.key === "Escape") setDraft(value);
        }}
      />
    </label>
  );
}
