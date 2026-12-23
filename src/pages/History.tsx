import { useEffect, useState } from "react";
import { command, query, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon } from "../icons";
import type { HistoryEntry, Snapshot, Tab } from "../types";
import { dayLabel, formatClock, hostOf } from "../util";

const PAGE = 100;

export function History({ snapshot, tab }: { snapshot: Snapshot; tab: Tab }) {
  const [search, setSearch] = useState("");
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [more, setMore] = useState(false);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const version = snapshot.versions.history;

  useEffect(() => {
    let current = true;
    query({ type: "history", search: search || undefined, limit: PAGE })
      .then((list) => {
        if (!current) return;
        setEntries(list);
        setMore(list.length === PAGE);
        setSelected(new Set());
      })
      .catch((e) => console.error(e));
    return () => {
      current = false;
    };
  }, [search, version]);

  const loadMore = () => {
    const last = entries?.[entries.length - 1];
    if (!last) return;
    query({ type: "history", search: search || undefined, before: last.time, limit: PAGE })
      .then((list) => {
        setEntries((previous) => [...(previous ?? []), ...list]);
        setMore(list.length === PAGE);
      })
      .catch((e) => console.error(e));
  };

  const toggle = (id: number) => {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    setSelected(next);
  };

  const remove = (ids: number[]) => {
    command({ type: "deleteVisits", ids }).catch((e) => console.error(e));
  };

  let day = "";
  return (
    <div className="page-column">
      <header className="page-header">
        <h1>History</h1>
        <input
          className="text-input search-input"
          type="search"
          aria-label="Search history"
          placeholder="Search history"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <button className="button" onClick={() => run({ type: "navigate", id: tab.id, input: "xiro://settings/privacy" })}>
          Clear browsing data…
        </button>
      </header>
      {snapshot.window.private && (
        <p className="hint">Pages you visit in this private window are not added to history.</p>
      )}
      {selected.size > 0 && (
        <div className="selection-bar">
          <span>{selected.size} selected</span>
          <button className="button danger" onClick={() => remove([...selected])}>
            Delete
          </button>
          <button className="button" onClick={() => setSelected(new Set())}>
            Cancel
          </button>
        </div>
      )}
      {entries?.length === 0 && (
        <p className="empty">{search ? "No pages match your search." : "Pages you visit will appear here."}</p>
      )}
      <ul className="list">
        {entries?.map((entry) => {
          const label = dayLabel(entry.time);
          const header = label !== day;
          day = label;
          return (
            <li key={entry.id}>
              {header && <h2 className="day">{label}</h2>}
              <div className="row">
                <input
                  type="checkbox"
                  aria-label={`Select ${entry.title || entry.url}`}
                  checked={selected.has(entry.id)}
                  onChange={() => toggle(entry.id)}
                />
                <time>{formatClock(entry.time)}</time>
                <SiteIcon url={entry.url} />
                <a
                  href={entry.url}
                  className="row-title"
                  title={entry.url}
                  draggable={false}
                  onClick={(e) => {
                    e.preventDefault();
                    if (e.ctrlKey) run({ type: "open", url: entry.url, disposition: "backgroundTab" });
                    else run({ type: "navigate", id: tab.id, input: entry.url });
                  }}
                  onAuxClick={(e) =>
                    e.button === 1 && run({ type: "open", url: entry.url, disposition: "backgroundTab" })
                  }
                >
                  {entry.title || entry.url}
                </a>
                <span className="row-detail">{hostOf(entry.url)}</span>
                <button
                  className="icon-button small"
                  aria-label="Delete from history"
                  title="Delete from history"
                  onClick={() => remove([entry.id])}
                >
                  <Icon name="close" size={13} />
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      {more && (
        <button className="button load-more" onClick={loadMore}>
          Show more
        </button>
      )}
    </div>
  );
}
