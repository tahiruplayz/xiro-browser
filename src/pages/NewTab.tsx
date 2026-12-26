import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent } from "react";
import { command, query, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon, Logo } from "../icons";
import type { BookmarkNode, NewTabConfig, Shortcut, Snapshot, Tab, Widget, WidgetKind, WidgetPlace } from "../types";
import { hostOf } from "../util";
import { useQuery } from "./useQuery";
import { Customise } from "./newtab/Customize";
import { WidgetBoard, WIDGET_META, greetingFor } from "./newtab/Widgets";
import { wallpaperStyle } from "./newtab/data";
import { usePageVisible } from "../shared/visibility";
import "./newtab/newtab.css";

/**
 * A wallpaper video is a decoded frame every 60th of a second, even when nobody
 * is looking. It stops with the window and starts again, from where it was, when
 * the window comes back.
 */
function WallpaperVideo({ src, still }: { src: string; still: boolean }) {
  const ref = useRef<HTMLVideoElement | null>(null);
  const visible = usePageVisible();
  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    // In performance mode the first frame is enough: a looping video decodes a
    // frame every 16 ms whether or not anyone is looking at it.
    if (visible && !still) void video.play().catch(() => undefined);
    else video.pause();
  }, [visible, still]);
  return <video ref={ref} className="nt-video" src={src} autoPlay muted loop playsInline aria-hidden="true" />;
}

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

/** The most shortcuts the settings store keeps; the panel says the same. */
const MAX_SHORTCUTS = 12;

/**
 * Turns what was typed into an absolute address, or null.
 * `youtube.com` → `https://youtube.com`; `http://nas:8080/x` is kept; spaces and
 * dotless text are refused rather than guessed at. The engine applies the same rule.
 */
export function shortcutAddress(input: string): string | null {
  const text = input.trim();
  if (!text || /\s/.test(text)) return null;
  if (/^https?:\/\//i.test(text)) return text.length > 8 ? text : null;
  if (text.includes("://")) return null;
  if (!text.split("/")[0].includes(".")) return null;
  return `https://${text}`;
}

function shortcutLabel(shortcut: Shortcut): string {
  if (shortcut.name.trim()) return shortcut.name.trim();
  return hostOf(shortcut.url);
}

interface Props {
  snapshot: Snapshot;
  tab: Tab;
  onError: (message: string) => void;
}

const DEFAULT_WALLPAPER: NewTabConfig["wallpaper"] = { kind: "builtin", id: "midnight" };

/** Rough pixel sizes of one grid cell, used when a widget is created in free mode. */
const CELL_PX = 88;
const ROW_PX = 76;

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
  const [addingShortcut, setAddingShortcut] = useState(false);
  const [shortcutName, setShortcutName] = useState("");
  const [shortcutUrl, setShortcutUrl] = useState("");
  const [shortcutError, setShortcutError] = useState<string | null>(null);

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
      let rows = 0;
      let bottomPx = 24;
      let nextId = 1;
      for (const widget of config.widgets) {
        rows = Math.max(rows, widget.y + widget.h);
        bottomPx = Math.max(bottomPx, (widget.place ? widget.place.y + widget.place.h : (widget.y + widget.h) * ROW_PX) + 16);
        nextId = Math.max(nextId, widget.id + 1);
      }
      const widget: Widget =
        config.widgetLayout === "free"
          ? {
              id: nextId,
              kind,
              x: 0,
              y: 0,
              w: meta.w,
              h: meta.h,
              // Below whatever is already on the page, so nothing lands on top.
              place: { x: 32, y: bottomPx, w: meta.w * CELL_PX, h: meta.h * ROW_PX },
              options: {},
            }
          : { id: nextId, kind, x: 0, y: rows, w: meta.w, h: meta.h, place: null, options: {} };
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

  const placeWidget = useCallback(
    (id: number, place: WidgetPlace) => {
      if (!config) return;
      apply({ ...config, widgets: config.widgets.map((w) => (w.id === id ? { ...w, place } : w)) });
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

  const shortcuts = settings?.settings.shortcuts ?? [];

  const saveShortcut = (event: FormEvent) => {
    event.preventDefault();
    const address = shortcutAddress(shortcutUrl);
    if (!address) {
      setShortcutError("Enter an address such as youtube.com");
      return;
    }
    if (shortcuts.length >= MAX_SHORTCUTS) {
      setShortcutError(`You can pin up to ${MAX_SHORTCUTS} shortcuts.`);
      return;
    }
    const name = shortcutName.trim() || hostOf(address);
    const next = [...shortcuts, { name, url: address }];
    setShortcutError(null);
    setAddingShortcut(false);
    setShortcutName("");
    setShortcutUrl("");
    command({ type: "updateSettings", patch: { shortcuts: next } }).catch((error) =>
      onError(String(error)),
    );
  };

  const removeShortcut = (url: string) => {
    const next = shortcuts.filter((shortcut) => shortcut.url !== url);
    command({ type: "updateSettings", patch: { shortcuts: next } }).catch((error) =>
      onError(String(error)),
    );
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
          <WallpaperVideo src={wallpaper.path} still={snapshot.window.settings.performanceMode === "performance"} />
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

          {isPrivate && (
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
          )}

          {config?.showQuickLinks !== false && !isPrivate && (shortcuts.length > 0 || (sites?.length ?? 0) > 0 || addingShortcut) && (
            <div className="top-sites" aria-label="Shortcuts and most visited">
              {shortcuts.map((shortcut) => (
                <div className="top-site pinned" key={shortcut.url}>
                  <button
                    className="top-site-hit"
                    title={shortcut.url}
                    onClick={(e) =>
                      e.ctrlKey
                        ? run({ type: "open", url: shortcut.url, disposition: "backgroundTab" })
                        : open(shortcut.url)
                    }
                    onAuxClick={(e) => e.button === 1 && run({ type: "open", url: shortcut.url, disposition: "backgroundTab" })}
                  >
                    <span className="top-site-icon">
                      <SiteIcon url={shortcut.url} favicon={null} />
                    </span>
                    <span className="top-site-name">{shortcutLabel(shortcut)}</span>
                  </button>
                  <button
                    type="button"
                    className="top-site-remove"
                    title={`Unpin ${shortcutLabel(shortcut)}`}
                    aria-label={`Unpin ${shortcutLabel(shortcut)}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      removeShortcut(shortcut.url);
                    }}
                  >
                    <Icon name="close" size={11} />
                  </button>
                </div>
              ))}

              {!isPrivate &&
                (sites ?? [])
                  .filter((site) => !shortcuts.some((shortcut) => shortcut.url === site.url))
                  .map((site) => (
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

              {shortcuts.length < MAX_SHORTCUTS && (
                <button
                  type="button"
                  className="top-site top-site-add"
                  title="Pin a site to this page"
                  onClick={() => {
                    setShortcutError(null);
                    setAddingShortcut((open) => !open);
                  }}
                >
                  <span className="top-site-icon">
                    <Icon name="plus" size={18} />
                  </span>
                  <span className="top-site-name">{addingShortcut ? "Cancel" : "Add shortcut"}</span>
                </button>
              )}
            </div>
          )}

          {addingShortcut && !isPrivate && (
            <form className="shortcut-form card" onSubmit={saveShortcut} aria-label="Pin a shortcut">
              <div className="shortcut-fields">
                <label>
                  <span>Name</span>
                  <input
                    value={shortcutName}
                    placeholder="YouTube"
                    autoFocus
                    onChange={(e) => setShortcutName(e.target.value)}
                  />
                </label>
                <label>
                  <span>Address</span>
                  <input
                    value={shortcutUrl}
                    placeholder="youtube.com"
                    spellCheck={false}
                    onChange={(e) => {
                      setShortcutUrl(e.target.value);
                      setShortcutError(null);
                    }}
                  />
                </label>
                <button type="submit" className="shortcut-save">
                  Pin it
                </button>
              </div>
              {shortcutError && <p className="shortcut-error">{shortcutError}</p>}
              {!shortcutError && (
                <p className="shortcut-hint">
                  Pinned sites stay at the front of this row. You can pin {MAX_SHORTCUTS} of them.
                </p>
              )}
            </form>
          )}

          {config && config.widgetLayout === "grid" && config.widgets.length > 0 && (
            <WidgetBoard
              widgets={config.widgets}
              editable={customising}
              layout="grid"
              bookmarks={board}
              topSites={sites ?? []}
              onMove={moveWidget}
              onResize={resizeWidget}
              onPlace={placeWidget}
              onOption={setOption}
              onRemove={removeWidget}
              onOpen={open}
            />
          )}
        </div>
      </div>

      {/* Free placement lives on its own layer across the whole page, so a widget
          can be dropped anywhere on the wallpaper — over the hero, in a corner —
          and stays exactly where it was left. */}
      {config && config.widgetLayout === "free" && config.widgets.length > 0 && (
        <div className="nt-freelayer">
          <WidgetBoard
            widgets={config.widgets}
            editable={customising}
            layout="free"
            bookmarks={board}
            topSites={sites ?? []}
            onMove={moveWidget}
            onResize={resizeWidget}
            onPlace={placeWidget}
            onOption={setOption}
            onRemove={removeWidget}
            onOpen={open}
          />
        </div>
      )}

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
