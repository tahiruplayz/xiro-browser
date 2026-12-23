import { useEffect, useState } from "react";
import { query } from "../api";
import { DownloadRow } from "../shared/DownloadRow";
import type { Command, DownloadEntry } from "../types";
import { choose } from "./choose";

export function DownloadsPopup({ version, more }: { version: number; more: Command }) {
  const [list, setList] = useState<DownloadEntry[] | null>(null);

  useEffect(() => {
    query({ type: "downloads" })
      .then(setList)
      .catch((e) => {
        console.error(e);
        setList([]);
      });
  }, [version]);

  if (!list) return null;
  return (
    <div className="panel downloads-popup">
      <h2>Downloads</h2>
      {list.length === 0 && <p className="hint">Files you download appear here.</p>}
      {list.slice(0, 5).map((d) => <DownloadRow key={d.id} download={d} />)}
      <div className="separator" />
      <button type="button" className="menu-item" onClick={() => void choose(more)}>
        <span className="menu-label">Show all downloads</span>
        <span className="shortcut">Ctrl+J</span>
      </button>
    </div>
  );
}
