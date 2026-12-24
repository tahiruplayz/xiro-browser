import { useEffect, useState, type FormEvent } from "react";
import { command, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon, Logo } from "../icons";
import type { Snapshot, Tab } from "../types";
import { hostOf } from "../util";
import { useQuery } from "./useQuery";

/** Shows whether the built-in XIRO Search index is live, with real counts. */
function XiroSearchStatus({ base }: { base: string }) {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(() => {
      fetch(`${base.replace(/\/+$/, "")}/api/stats`, { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : Promise.reject(new Error(`HTTP ${r.status}`))))
        .then((d: { documents?: number; hosts?: number }) => {
          if (cancelled) return;
          if (typeof d.documents === "number" && d.documents > 0) {
            setText(
              `XIRO Search index: ${d.documents.toLocaleString()} pages from ${(d.hosts ?? 0).toLocaleString()} sites, crawled locally.`,
            );
          } else {
            setText("XIRO Search is running but its index is empty — run a crawl to fill it.");
          }
        })
        .catch(() => {
          if (!cancelled) setText("XIRO Search is not running — start xiro-search serve to use your own index.");
        });
    }, 150);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [base]);
  if (!text) return null;
  return (
    <p className="xiro-status" role="status">
      <Icon name="search" size={13} /> {text}
    </p>
  );
}

interface Props {
  snapshot: Snapshot;
  tab: Tab;
  onError: (message: string) => void;
}

export function NewTab({ snapshot, tab, onError }: Props) {
  const [text, setText] = useState("");
  const [sites] = useQuery({ type: "topSites", limit: 8 }, snapshot.versions.history);
  const isPrivate = snapshot.window.private;
  const useXiro = snapshot.window.settings.searchEngineIsXiro;
  const xiroBase = snapshot.window.settings.xiroSearchUrl.replace(/\/+$/, "");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [active, setActive] = useState(-1);

  // Suggestions come straight from the XIRO index; if the service is not
  // running the list simply stays empty and typing still works.
  useEffect(() => {
    if (!useXiro) {
      setSuggestions([]);
      return;
    }
    const query = text.trim();
    if (!query) {
      setSuggestions([]);
      setActive(-1);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      fetch(`${xiroBase}/api/suggest?q=${encodeURIComponent(query)}`, { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : { suggestions: [] }))
        .then((d: { suggestions?: string[] }) => {
          if (cancelled) return;
          setSuggestions(
            (d.suggestions ?? [])
              .filter((s) => s.toLowerCase() !== query.toLowerCase())
              .slice(0, 6),
          );
          setActive(-1);
        })
        .catch(() => {
          if (!cancelled) setSuggestions([]);
        });
    }, 90);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [text, useXiro, xiroBase]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const input = active >= 0 && suggestions[active] ? suggestions[active] : text;
    if (!input.trim()) return;
    setSuggestions([]);
    setActive(-1);
    command({ type: "navigate", id: tab.id, input }).catch((e) => onError(String(e)));
  };

  return (
    <div className="newtab">
      <div className="brand">
        <Logo size={56} />
        <h1>XIRO</h1>
        <p>Browse beyond ordinary.</p>
      </div>
      <form className="hero-search" onSubmit={submit} role="search">
        <Icon name="search" size={18} />
        <input
          aria-label="Search the web"
          placeholder={`Search with ${snapshot.window.settings.searchEngineName} or enter address`}
          value={text}
          spellCheck={false}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && suggestions.length) {
              e.preventDefault();
              setActive((i) => (i + 1) % suggestions.length);
            } else if (e.key === "ArrowUp" && suggestions.length) {
              e.preventDefault();
              setActive((i) => (i - 1 + suggestions.length) % suggestions.length);
            } else if (e.key === "Escape") {
              setSuggestions([]);
              setActive(-1);
            }
          }}
        />
      </form>
      {suggestions.length > 0 && (
        <ul className="hero-suggest" role="listbox" aria-label="XIRO Search suggestions">
          {suggestions.map((s, i) => (
            <li key={s}>
              <button
                role="option"
                aria-selected={i === active}
                className={i === active ? "on" : undefined}
                onMouseDown={(e) => {
                  e.preventDefault();
                  setSuggestions([]);
                  setActive(-1);
                  command({ type: "navigate", id: tab.id, input: s }).catch((err) => onError(String(err)));
                }}
                onMouseEnter={() => setActive(i)}
              >
                <Icon name="search" size={13} />
                <span>{s}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {snapshot.window.settings.searchEngineIsXiro && (
        <XiroSearchStatus base={snapshot.window.settings.xiroSearchUrl} />
      )}
      {isPrivate ? (
        <div className="private-note card">
          <Icon name="incognito" size={28} />
          <div>
            <h2>You're browsing privately</h2>
            <p>
              XIRO won't save your history, cookies or site data from this window, and forgets them when you close it.
              Downloaded files and bookmarks you add are kept. Websites, your employer or your internet provider can
              still see what you visit.
            </p>
          </div>
        </div>
      ) : (
        sites &&
        sites.length > 0 && (
          <div className="top-sites" aria-label="Most visited">
            {sites.map((site) => (
              <button
                key={site.url}
                className="top-site"
                title={site.url}
                onClick={(e) =>
                  e.ctrlKey
                    ? run({ type: "open", url: site.url, disposition: "backgroundTab" })
                    : run({ type: "navigate", id: tab.id, input: site.url })
                }
                onAuxClick={(e) =>
                  e.button === 1 && run({ type: "open", url: site.url, disposition: "backgroundTab" })
                }
              >
                <span className="top-site-icon">
                  <SiteIcon url={site.url} favicon={site.favicon} />
                </span>
                <span className="top-site-name">{site.title || hostOf(site.url)}</span>
              </button>
            ))}
          </div>
        )
      )}
    </div>
  );
}
