import { useEffect, useState } from "react";
import { command, query, run } from "../api";
import { Icon } from "../icons";
import type { Command, PermissionKind, SiteInfo, TabId } from "../types";
import { PERMISSION_LABELS } from "../util";
import { choose } from "./choose";

export function SiteInfoPopup({ tab, version, more }: { tab: TabId; version: number; more: Command }) {
  const [info, setInfo] = useState<SiteInfo | null>(null);
  const [changes, setChanges] = useState(0);

  useEffect(() => {
    query({ type: "siteInfo", id: tab })
      .then(setInfo)
      .catch((e) => console.error(e));
  }, [tab, version, changes]);

  if (!info) return <div className="panel site-info" />;

  const set = (kind: PermissionKind, allow: boolean | null) => {
    if (!info.origin) return;
    command({ type: "setPermission", origin: info.origin, kind, allow })
      .then(() => setChanges((n) => n + 1))
      .catch((e) => console.error(e));
  };

  return (
    <div className="panel site-info">
      <h2 className="selectable">{info.host ?? info.url}</h2>
      <div className={`security ${info.secure ? "secure" : "insecure"}`}>
        <Icon name={info.secure ? "lock" : "warning"} size={18} />
        <div>
          <strong>{info.secure ? "Connection is secure" : "Connection is not secure"}</strong>
          <span>
            {info.secure
              ? "Information you send to this site is encrypted."
              : "Don't enter passwords or card details on this site."}
          </span>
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
