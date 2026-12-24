import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent } from "react";
import { command, query, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon, Logo } from "../icons";
import type { BookmarkNode, NewTabConfig, Snapshot, Tab, Widget, WidgetKind } from "../types";
import { hostOf } from "../util";
import { useQuery } from "./useQuery";
import { Customise } from "./newtab/Customize";
import { WidgetBoard, WIDGET_META, greetingFor } from "./newtab/Widgets";
import { wallpaperStyle } from "./newtab/data";
import "./newtab/newtab.css";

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

const DEFAULT_WALLPAPER: NewTabConfig["wallpaper"] = { kind: "builtin", id: "midnight" };

export function NewTab({ snapshot, tab, onError }: Props) {
  const [text, setText] = useState("");
  const [sites] = useQuery({ type: "topSites", limit: 8 }, snapshot.versions.history);
  const [bookmarks] = useQuery({ type: "bookmarks" }, snapshot.versions.bookmarks);
  const [settings] = useQuery({ type: "settings" }, snapshot.versions.settings);
  const isPrivate = snapshot.window.private;
  const useXiro = snapshot.window.settings.searchEngineIsXiro;
  const xiroBase = snapshot.window.settings.xiroSearchUrl.replace(/\/+$/, "");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [active, setActive] = useState(-1);
  const [customising, setCustomising] = useState(false);

  // The page works from a local copy so dragging and typing feel instant, then
  // writes the whole configuration back (debounced) so nothing is lost.
  const [config, setConfig] = useState<NewTabConfig | null>(null);
  const pending = useRef<number | null>(null);
  const latest = useRef<NewTabConfig | null>(null);

  const stored = settings?.settings.newTab;
  useEffect(() => {
    if (stored && !latest.current) {
      setConfig(stored);
      latest.current = stored;
    }
  }, [stored]);

  const flush = useCallback(() => {
    const next = latest.current;
    if (!next) return;
    command({ type: "updateSettings", patch: { newTab: next } }).catch((error) => onError(String(error)));
  }, [onError]);

  const apply = useCallback(
    (next: NewTabConfig) => {
      setConfig(next);
      latest.current = next;
      if (pending.current) window.clearTimeout(pending.current);
      pending.current = window.setTimeout(flush, 260);
    },
    [flush],
  );

  useEffect(
    () => () => {
      if (pending.current) {
        window.clearTimeout(pending.current);
        flush();
      }
    },
    [flush],
  );

  const addWidget = useCallback(
    (kind: WidgetKind) => {
      if (!config) return;
      const meta = WIDGET_META[kind];
      let bottom = 0;
      let nextId = 1;
      for (const widget of config.widgets) {
        bottom = Math.max(bottom, widget.y + widget.h);
        nextId = Math.max(nextId, widget.id + 1);
      }
      const widget: Widget = { id: nextId, kind, x: 0, y: bottom, w: meta.w, h: meta.h, options: {} };
      apply({ ...config, widgets: [...config.widgets, widget] });
    },
    [config, apply],
  );

  const moveWidget = useCallback(
    (id: number, x: number, y: number) => {
      if (!config) return;
      apply({ ...config, widgets: config.widgets.map((w) => (w.id === id ? { ...w, x, y } : w)) });
    },
    [config, apply],
  );

  const resizeWidget = useCallback(
    (id: number, w: number, h: number) => {
      if (!config) return;
      apply({ ...config, widgets: config.widgets.map((item) => (item.id === id ? { ...item, w, h } : item)) });
    },
    [config, apply],
  );

  const setOption = useCallback(
    (id: number, key: string, value: string) => {
      if (!config) return;
      apply({
        ...config,
        widgets: config.widgets.map((item) =>
          item.id === id ? { ...item, options: { ...item.options, [key]: value } } : item,
        ),
      });
    },
    [config, apply],
  );

  const removeWidget = useCallback(
    (id: number) => {
      if (!config) return;
      apply({ ...config, widgets: config.widgets.filter((item) => item.id !== id) });
    },
    [config, apply],
  );

  // Suggestions come straight from the XIRO index; if the service is not
  // running the list simply stays empty and typing still works.
  useEffect(() => {
    if (!useXiro) {
      setSuggestions([]);
      return;
    }
    const search = text.trim();
    if (!search) {
      setSuggestions([]);
      setActive(-1);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      fetch(`${xiroBase}/api/suggest?q=${encodeURIComponent(search)}`, { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : { suggestions: [] }))
        .then((d: { suggestions?: string[] }) => {
          if (cancelled) return;
          setSuggestions(
            (d.suggestions ?? []).filter((s) => s.toLowerCase() !== search.toLowerCase()).slice(0, 6),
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

  const open = (url: string) => {
    command({ type: "navigate", id: tab.id, input: url }).catch((error) => onError(String(error)));
  };

  const now = new Date();
  const greeting = config?.greeting?.trim() || greetingFor(now);
  const wallpaper = config?.wallpaper ?? DEFAULT_WALLPAPER;
  const board = useMemo<BookmarkNode[]>(() => bookmarks ?? [], [bookmarks]);
  const style = {
    "--nt-accent": config?.accent ?? "#ff3b52",
    "--nt-gap": `${12 * (config?.spacing ?? 1)}px`,
    "--nt-scale": String(config?.fontScale ?? 1),
  } as CSSProperties;
  const background = wallpaperStyle(wallpaper, config?.accent ?? "#ff3b52");

  return (
    <div className={`nt-root align-${config?.align ?? "center"} layout-${config?.layout ?? "stacked"}`} style={style}>
      <div className="nt-wallpaper" style={background}>
        {wallpaper.kind === "video" && (
          <video className="nt-video" src={wallpaper.path} autoPlay muted loop playsInline aria-hidden="true" />
        )}
        {wallpaper.kind === "image" && <div className="nt-photo" style={{ backgroundImage: `url("${wallpaper.path}")` }} />}
        {wallpaper.kind === "animated" && <div className={`nt-anim nt-anim-${wallpaper.id}`} aria-hidden="true" />}
      </div>
      <div
        className="nt-scrim"
        style={{ opacity: config?.overlay ?? 0.25 }}
        aria-hidden="true"
      />
      <div
        className="nt-wash"
        style={{ backdropFilter: `blur(${config?.blur ?? 0}px)`, WebkitBackdropFilter: `blur(${config?.blur ?? 0}px)`, filter: `brightness(${config?.brightness ?? 1})` }}
        aria-hidden="true"
      />

      <div className="nt-scroll">
        <div className="nt-content">
          {config?.showClock && (
            <div className="nt-hero-clock">
              {now.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}
            </div>
          )}
          {config?.showDate && (
            <p className="nt-hero-date">
              {now.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}
            </p>
          )}
          {config?.showLogo && (
            <div className="brand">
              <Logo size={56} />
              <h1>XIRO</h1>
              <p>{greeting}</p>
            </div>
          )}
          {config?.showSearch !== false && (
            <>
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
              {snapshot.window.settings.searchEngineIsXiro && <XiroSearchStatus base={snapshot.window.settings.xiroSearchUrl} />}
            </>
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
            config?.showQuickLinks &&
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
                        : open(site.url)
                    }
                    onAuxClick={(e) => e.button === 1 && run({ type: "open", url: site.url, disposition: "backgroundTab" })}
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

          {config && config.widgets.length > 0 && (
            <WidgetBoard
              widgets={config.widgets}
              editable={customising}
              bookmarks={board}
              topSites={sites ?? []}
              onMove={moveWidget}
              onResize={resizeWidget}
              onOption={setOption}
              onRemove={removeWidget}
              onOpen={open}
            />
          )}
        </div>
      </div>

      <button
        type="button"
        className={`nt-customise${customising ? " on" : ""}`}
        title="Change the wallpaper, layout and widgets"
        onClick={() => setCustomising((open) => !open)}
      >
        <Icon name="sparkle" size={15} />
        <span>{customising ? "Done" : "Customise"}</span>
      </button>

      {customising && config && (
        <Customise config={config} onChange={apply} onAddWidget={addWidget} onClose={() => setCustomising(false)} />
      )}
    </div>
  );
}

/** Kept for the engine's "settings changed" path: re-read the stored page. */
export async function reloadNewTabConfig(): Promise<NewTabConfig | null> {
  try {
    const info = await query({ type: "settings" });
    return info.settings.newTab;
  } catch {
    return null;
  }
}
