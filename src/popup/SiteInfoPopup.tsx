import { useEffect, useState } from "react";
import { command, query, run } from "../api";
import { Icon } from "../icons";
import type { Command, PermissionKind, SiteInfo, TabId } from "../types";
import { isLocal, PERMISSION_LABELS } from "../util";
import { choose } from "./choose";

export function SiteInfoPopup({ tab, version, more }: { tab: TabId; version: number; more: Command }) {
  const [info, setInfo] = useState<SiteInfo | null>(null);
  const [changes, setChanges] = useState(0);

  useEffect(() => {
    query({ type: "siteInfo", id: tab })
      .then(setInfo)
      .catch((e) => console.error(e));
  }, [tab, version, changes]);

  if (!info) return null;

  const set = (kind: PermissionKind, allow: boolean | null) => {
    if (!info.origin) return;
    command({ type: "setPermission", origin: info.origin, kind, allow })
      .then(() => setChanges((n) => n + 1))
      .catch((e) => console.error(e));
  };

  // Plain HTTP to this computer never crosses a network.
  const local = !info.secure && !!info.host && isLocal(info.host);
  const [kind, icon, title, detail] = info.untrusted
    ? ([
        "insecure",
        "warning",
        "Connection is not secure",
        "This site's certificate is not valid. Don't enter passwords or card details.",
      ] as const)
    : info.failed
      ? (["local", "info", "Page not loaded", "XIRO could not open this page."] as const)
      : info.secure
        ? (["secure", "lock", "Connection is secure", "Information you send to this site is encrypted."] as const)
        : local
          ? (["local", "info", "Local connection", "This page comes from your own computer."] as const)
          : ([
              "insecure",
              "warning",
              "Connection is not secure",
              "Don't enter passwords or card details on this site.",
            ] as const);

  return (
    <div className="panel site-info">
      <h2 className="selectable">{info.host ?? info.url}</h2>
      <div className={`security ${kind}`}>
        <Icon name={icon} size={18} />
        <div>
          <strong>{title}</strong>
          <span>{detail}</span>
        </div>
      </div>
      {info.private && <p className="hint">Private window: permissions and cookies are forgotten when it closes.</p>}
      {info.permissions.length > 0 && (
        <>
          <div className="separator" />
          {info.permissions.map((p) => (
            <label key={p.kind} className="permission">
              <span>{PERMISSION_LABELS[p.kind]}</span>
              <select
                className="text-input"
                value={p.allow ? "allow" : "block"}
                onChange={(e) => set(p.kind, e.target.value === "ask" ? null : e.target.value === "allow")}
              >
                <option value="allow">Allow</option>
                <option value="block">Block</option>
                <option value="ask">Ask again</option>
              </select>
            </label>
          ))}
        </>
      )}
      <div className="separator" />
      {info.origin && (
        <button
          type="button"
          className="menu-item"
          onClick={() => {
            run({ type: "clearSiteData", id: tab });
            run({ type: "hideOverlay" });
          }}
        >
          <span className="menu-icon">
            <Icon name="cookie" size={15} />
          </span>
          <span className="menu-label">Clear cookies and site data</span>
        </button>
      )}
      <button type="button" className="menu-item" onClick={() => void choose(more)}>
        <span className="menu-icon">
          <Icon name="settings" size={15} />
        </span>
        <span className="menu-label">Site permissions</span>
      </button>
    </div>
  );
}
