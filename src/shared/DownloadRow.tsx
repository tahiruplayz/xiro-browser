// One download, in the popup and on the downloads page.

import { useState } from "react";
import { command } from "../api";
import { Icon, type IconName } from "../icons";
import type { DownloadActionName, DownloadEntry } from "../types";
import { formatBytes, hostOf } from "../util";
import "./download-row.css";

function status(d: DownloadEntry): string {
  const size = d.total > 0 ? formatBytes(d.total) : formatBytes(d.received);
  switch (d.state) {
    case "inProgress":
      return d.total > 0 ? `${formatBytes(d.received)} of ${formatBytes(d.total)}` : formatBytes(d.received);
    case "paused":
      return `Paused · ${formatBytes(d.received)}${d.total > 0 ? ` of ${formatBytes(d.total)}` : ""}`;
    case "completed":
      return d.exists ? `${size} · ${hostOf(d.url)}` : "Moved or deleted";
    case "cancelled":
      return "Cancelled";
    case "failed":
      return d.reason ? `Failed · ${d.reason}` : "Failed";
  }
}

export function DownloadRow({ download: d }: { download: DownloadEntry }) {
  const [error, setError] = useState<string | null>(null);
  const act = (action: DownloadActionName) => {
    setError(null);
    command({ type: "download", id: d.id, action }).catch((e) => setError(String(e)));
  };

  const running = d.state === "inProgress" || d.state === "paused";
  const done = d.state === "completed" && d.exists;
  const actions: { action: DownloadActionName; icon: IconName; label: string }[] = [];
  if (running && d.controllable) {
    actions.push(
      d.state === "paused"
        ? { action: "resume", icon: "play", label: "Resume" }
        : { action: "pause", icon: "pause", label: "Pause" },
      { action: "cancel", icon: "close", label: "Cancel" },
    );
  }
  if (done) actions.push({ action: "showInFolder", icon: "folder", label: "Show in folder" });
  if (d.state === "cancelled" || d.state === "failed") actions.push({ action: "retry", icon: "retry", label: "Try again" });
  if (!running) actions.push({ action: "remove", icon: "trash", label: "Remove from list" });

  const progress = d.total > 0 ? Math.min(100, (d.received / d.total) * 100) : null;
  return (
    <div className={`download-row ${d.state}`} data-download={d.id}>
      <span className="download-icon">
        <Icon name="file" size={20} />
      </span>
      <div className="download-main">
        {done && !d.dangerous ? (
          <button type="button" className="download-name link" title={d.path} onClick={() => act("open")}>
            {d.name}
          </button>
        ) : (
          <span className="download-name" title={d.path}>
            {d.name}
          </span>
        )}
        <span className="download-status">{error ?? status(d)}</span>
        {done && d.dangerous && (
          <span className="download-warning">
            This type of file can harm your computer.{" "}
            <button type="button" className="link" onClick={() => act("openAnyway")}>
              Open anyway
            </button>
          </span>
        )}
        {running && (
          <div className={`progress${progress === null && d.state === "inProgress" ? " indeterminate" : ""}`}>
            <span style={progress === null ? undefined : { width: `${progress}%` }} />
          </div>
        )}
      </div>
      <div className="download-actions">
        {actions.map((a) => (
          <button
            key={a.action}
            type="button"
            className="icon-button small"
            aria-label={a.label}
            title={a.label}
            onClick={() => act(a.action)}
          >
            <Icon name={a.icon} size={14} />
          </button>
        ))}
      </div>
    </div>
  );
}
