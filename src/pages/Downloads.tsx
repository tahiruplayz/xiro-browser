import { useState } from "react";
import { run } from "../api";
import { DownloadRow } from "../shared/DownloadRow";
import type { Snapshot } from "../types";
import { dayLabel } from "../util";
import { useQuery } from "./useQuery";

export function Downloads({ snapshot }: { snapshot: Snapshot }) {
  const [list] = useQuery({ type: "downloads" }, snapshot.versions.downloads);
  const [search, setSearch] = useState("");
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = list?.filter((d) => words.every((w) => d.name.toLowerCase().includes(w) || d.url.includes(w)));

  let day = "";
  return (
    <div className="page-column">
      <header className="page-header">
        <h1>Downloads</h1>
        <input
          className="text-input search-input"
          type="search"
          aria-label="Search downloads"
          placeholder="Search downloads"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <button className="button" onClick={() => run({ type: "openDownloadsFolder" })}>
          Open folder
        </button>
        <button className="button" disabled={!list?.length} onClick={() => run({ type: "clearDownloads" })}>
          Clear list
        </button>
      </header>
      {shown?.length === 0 && (
        <p className="empty">{search ? "No downloads match your search." : "Files you download will appear here."}</p>
      )}
      <ul className="list">
        {shown?.map((d) => {
          const label = dayLabel(d.started);
          const header = label !== day;
          day = label;
          return (
            <li key={d.id}>
              {header && <h2 className="day">{label}</h2>}
              <div className="card row-card">
                <DownloadRow download={d} />
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
