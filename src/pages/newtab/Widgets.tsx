// The New Tab widget board.
//
// Every widget draws real data only: the clock from the system clock, weather
// from Open-Meteo, notes and to-dos from what the user typed, bookmarks and
// recent sites from the browser's own store, memory and battery from the
// platform (or an explicit "not available" when the platform says nothing).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { query } from "../../api";
import type { BookmarkNode, SystemReading, TopSite, Widget, WidgetKind, WidgetPlace } from "../../types";
import { Icon, type IconName } from "../../icons";
import { hostOf, letterTile } from "../../util";
import { usePageVisible, useVisiblePoll } from "../../shared/visibility";
import { fetchWeather, geocode, minutesToClock, weatherLabel, type WeatherNow } from "./data";

export const WIDGET_META: Record<WidgetKind, { label: string; icon: IconName; w: number; h: number }> = {
  clock: { label: "Clock", icon: "clock", w: 4, h: 2 },
  date: { label: "Date", icon: "calendar", w: 4, h: 2 },
  worldClock: { label: "World clock", icon: "globe", w: 4, h: 3 },
  weather: { label: "Weather", icon: "cloud", w: 4, h: 3 },
  notes: { label: "Notes", icon: "note", w: 4, h: 3 },
  todos: { label: "To-do", icon: "list", w: 4, h: 4 },
  calendar: { label: "Calendar", icon: "calendar", w: 4, h: 4 },
  bookmarks: { label: "Bookmarks", icon: "bookmark", w: 3, h: 3 },
  quickLinks: { label: "Quick links", icon: "plus", w: 3, h: 3 },
  recentSites: { label: "Recently visited", icon: "history", w: 3, h: 3 },
  systemStats: { label: "CPU and memory", icon: "cpu", w: 4, h: 3 },
  battery: { label: "Battery", icon: "battery", w: 3, h: 2 },
};

export const WIDGET_ORDER: WidgetKind[] = [
  "clock",
  "date",
  "worldClock",
  "weather",
  "notes",
  "todos",
  "calendar",
  "bookmarks",
  "quickLinks",
  "recentSites",
  "systemStats",
  "battery",
];

const COLUMNS = 12;
const ROW_HEIGHT = 64;
const GAP = 12;

interface BoardProps {
  widgets: Widget[];
  editable: boolean;
  /** "free" places widgets in pixels anywhere on the page; "grid" snaps them. */
  layout: "grid" | "free";
  bookmarks: BookmarkNode[];
  topSites: TopSite[];
  onMove: (id: number, x: number, y: number) => void;
  onResize: (id: number, w: number, h: number) => void;
  /** Free placement, in pixels from the page's top-left corner. */
  onPlace: (id: number, place: WidgetPlace) => void;
  onOption: (id: number, key: string, value: string) => void;
  onRemove: (id: number) => void;
  onOpen: (url: string) => void;
}

/**
 * One drag or resize in flight.
 *
 * The widget follows the pointer in pixels, untouched by the grid, and only
 * snaps to a cell when the pointer is released. The transform is written
 * straight to the node inside a frame callback, so moving never re-renders the
 * board; the layout is written once, on release.
 */
interface DragState {
  id: number;
  mode: "move" | "resize";
  startX: number;
  startY: number;
  originX: number;
  originY: number;
  originW: number;
  originH: number;
  originPxW: number;
  originPxH: number;
  cellW: number;
  cellH: number;
  /** One column's width in pixels, without the gap. */
  rawW: number;
  /** Where the widget is now, in pixels from the page's top-left corner. */
  originLeft: number;
  originTop: number;
}

export function WidgetBoard(props: BoardProps) {
  const { widgets, editable, onMove, onResize, onPlace } = props;
  const board = useRef<HTMLDivElement | null>(null);
  const nodes = useRef(new Map<number, HTMLElement>());
  const drag = useRef<DragState | null>(null);
  const latest = useRef({ dx: 0, dy: 0 });
  const frame = useRef(0);
  const [draggingId, setDraggingId] = useState<number | null>(null);
  const [menu, setMenu] = useState<number | null>(null);
  const [boardSize, setBoardSize] = useState({ w: 0, h: 0 });
  /** Where the widget under the pointer is right now, in free mode. */
  const [live, setLive] = useState<{ id: number; place: WidgetPlace } | null>(null);

  const free = props.layout === "free";
  /** Where a widget sits in free mode; grid coordinates when it was never dragged. */
  const placeOf = useCallback(
    (widget: Widget, boardW: number): WidgetPlace => {
      if (widget.place) return widget.place;
      const cellW = (boardW - GAP * (COLUMNS - 1)) / COLUMNS;
      return {
        x: widget.x * (cellW + GAP),
        y: widget.y * (ROW_HEIGHT + GAP),
        w: widget.w * cellW + (widget.w - 1) * GAP,
        h: widget.h * ROW_HEIGHT + (widget.h - 1) * GAP,
      };
    },
    [],
  );
  const clampPlace = useCallback(
    (place: WidgetPlace, boardW: number, boardH: number): WidgetPlace => {
      const minW = 140;
      const minH = 90;
      const w = Math.max(minW, Math.min(place.w, Math.max(minW, boardW)));
      const h = Math.max(minH, Math.min(place.h, Math.max(minH, boardH)));
      // A widget may hang over an edge, but never so far that it cannot be grabbed.
      const x = Math.max(48 - w, Math.min(place.x, boardW - 48));
      const y = Math.max(0, Math.min(place.y, boardH - 44));
      return { x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) };
    },
    [],
  );

  const geometry = useCallback(() => {
    const rect = board.current?.getBoundingClientRect();
    const width = rect?.width ?? 960;
    const cellW = (width - GAP * (COLUMNS - 1)) / COLUMNS;
    return { cellW: cellW + GAP, cellH: ROW_HEIGHT + GAP, rawW: cellW };
  }, []);

  const paint = useCallback(() => {
    frame.current = 0;
    const state = drag.current;
    if (!state) return;
    const { dx, dy } = latest.current;
    if (free) {
      // Free placement is drawn from React state: one inline style changes per
      // frame, and there is no imperative style to take back afterwards.
      const place =
        state.mode === "move"
          ? { x: state.originLeft + dx, y: state.originTop + dy, w: state.originPxW, h: state.originPxH }
          : {
              x: state.originLeft,
              y: state.originTop,
              w: Math.max(140, state.originPxW + dx),
              h: Math.max(90, state.originPxH + dy),
            };
      setLive({ id: state.id, place });
      return;
    }
    const node = nodes.current.get(state.id);
    if (!node) return;
    if (state.mode === "move") {
      node.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
    } else {
      const minW = state.rawW * 2 + GAP;
      const minH = ROW_HEIGHT * 2 + GAP;
      node.style.width = `${Math.max(minW, state.originPxW + dx)}px`;
      node.style.height = `${Math.max(minH, state.originPxH + dy)}px`;
    }
  }, [free]);

  const snap = useCallback((state: DragState, dx: number, dy: number) => {
    const stepX = Math.round(dx / state.cellW);
    const stepY = Math.round(dy / state.cellH);
    if (state.mode === "move") {
      return {
        x: Math.min(Math.max(0, state.originX + stepX), COLUMNS - state.originW),
        y: Math.max(0, state.originY + stepY),
        w: state.originW,
        h: state.originH,
      };
    }
    return {
      x: state.originX,
      y: state.originY,
      w: Math.min(Math.max(2, state.originW + stepX), COLUMNS - state.originX),
      h: Math.max(2, state.originH + stepY),
    };
  }, []);

  const start = useCallback(
    (event: React.PointerEvent, widget: Widget, mode: "move" | "resize") => {
      if (!(editable || free) || event.button !== 0) return;
      const node = (event.currentTarget as HTMLElement).closest<HTMLElement>(".nt-widget");
      if (!node) return;
      event.preventDefault();
      (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId);
      const { cellW, cellH, rawW } = geometry();
      const rect = node.getBoundingClientRect();
      const boardRect = board.current?.getBoundingClientRect();
      latest.current = { dx: 0, dy: 0 };
      drag.current = {
        id: widget.id,
        mode,
        startX: event.clientX,
        startY: event.clientY,
        originX: widget.x,
        originY: widget.y,
        originW: widget.w,
        originH: widget.h,
        originPxW: rect.width,
        originPxH: rect.height,
        cellW,
        cellH,
        rawW,
        originLeft: rect.left - (boardRect?.left ?? 0),
        originTop: rect.top - (boardRect?.top ?? 0),
      };
      if (!free) node.style.transition = "none";
      setDraggingId(widget.id);
    },
    [editable, free, geometry],
  );

  useEffect(() => {
    if (draggingId === null) return;

    const move = (event: PointerEvent) => {
      const state = drag.current;
      if (!state) return;
      latest.current = {
        dx: event.clientX - state.startX,
        dy: event.clientY - state.startY,
      };
      if (!frame.current) frame.current = requestAnimationFrame(paint);
    };

    const end = () => {
      const state = drag.current;
      drag.current = null;
      if (frame.current) {
        cancelAnimationFrame(frame.current);
        frame.current = 0;
      }
      setDraggingId(null);
      setLive(null);
      if (!state) return;
      const { dx, dy } = latest.current;
      if (free) {
        const size = board.current?.getBoundingClientRect();
        const moved =
          state.mode === "move"
            ? { x: state.originLeft + dx, y: state.originTop + dy, w: state.originPxW, h: state.originPxH }
            : {
                x: state.originLeft,
                y: state.originTop,
                w: state.originPxW + dx,
                h: state.originPxH + dy,
              };
        onPlace(state.id, clampPlace(moved, size?.width ?? 960, size?.height ?? 600));
        return;
      }
      const next = snap(state, dx, dy);
      const node = nodes.current.get(state.id);
      if (node) {
        // Hold the widget where it landed until React has painted the new grid
        // position; `useEffect` below then clears the inline styles.
        if (state.mode === "move") {
          node.style.transform = `translate3d(${(next.x - state.originX) * state.cellW}px, ${
            (next.y - state.originY) * state.cellH
          }px, 0)`;
        } else {
          node.style.width = "";
          node.style.height = "";
        }
      }
      if (next.x !== state.originX || next.y !== state.originY) onMove(state.id, next.x, next.y);
      if (next.w !== state.originW || next.h !== state.originH) onResize(state.id, next.w, next.h);
    };

    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
    };
  }, [draggingId, free, paint, snap, clampPlace, onMove, onResize, onPlace]);

  // The board has re-rendered with the committed layout: drop the inline styles
  // that were only holding the widget in place during the drag.
  useEffect(() => {
    if (free || drag.current) return;
    const id = requestAnimationFrame(() => {
      for (const node of nodes.current.values()) {
        node.style.transform = "";
        node.style.width = "";
        node.style.height = "";
        node.style.transition = "";
      }
    });
    return () => cancelAnimationFrame(id);
  }, [widgets, free]);

  // Free placement is measured against the board, so its size is kept current.
  // Measured before paint, so the first frame already has real coordinates.
  useLayoutEffect(() => {
    const node = board.current;
    if (!node || !free) return;
    const measure = () => {
      const rect = node.getBoundingClientRect();
      setBoardSize({ w: rect.width, h: rect.height });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    window.addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [free]);

  useEffect(() => {
    if (menu === null) return;
    const close = (event: MouseEvent) => {
      const el = event.target as HTMLElement;
      if (!el.closest(".nt-widget-menu")) setMenu(null);
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [menu]);

  const rows = useMemo(() => {
    let max = 4;
    for (const widget of widgets) max = Math.max(max, widget.y + widget.h);
    return max + 1;
  }, [widgets]);

  if (widgets.length === 0) {
    return (
      <div className="nt-board-empty">
        {editable ? "Add a widget from the panel on the right." : "No widgets yet — open Customise."}
      </div>
    );
  }

  return (
    <div
      className={`nt-board${free ? " free" : ""}${editable ? " editing" : ""}`}
      ref={board}
      style={free ? undefined : { gridTemplateRows: `repeat(${rows}, ${ROW_HEIGHT}px)` }}
    >
      {widgets.map((widget) => {
        return (
        <section
          key={widget.id}
          ref={(node) => {
            if (node) nodes.current.set(widget.id, node);
            else nodes.current.delete(widget.id);
          }}
          className={`nt-widget${editable ? " draggable" : ""}${draggingId === widget.id ? " dragging" : ""}${
            free ? " floating" : ""
          }`}
          style={
            free
              ? (() => {
                  const width = boardSize.w > 0 ? boardSize.w : 960;
                  const place = live && live.id === widget.id ? live.place : placeOf(widget, width);
                  return { left: `${place.x}px`, top: `${place.y}px`, width: `${place.w}px`, height: `${place.h}px` };
                })()
              : {
                  gridColumn: `${widget.x + 1} / span ${widget.w}`,
                  gridRow: `${widget.y + 1} / span ${widget.h}`,
                }
          }
        >
          {/* Only the header drags: a click in the widget body is a click. */}
          <header
            className="nt-widget-head"
            onPointerDown={(event) => {
              // In free mode a widget can always be picked up by its header, the way a
              // sticky note can; the grid only moves things while the board is being edited.
              if ((editable || free) && !(event.target as HTMLElement).closest("button")) {
                start(event, widget, "move");
              }
            }}
          >
            {editable && (
              <span className="nt-grip" aria-hidden="true">
                <Icon name="menu" size={12} />
              </span>
            )}
            <Icon name={WIDGET_META[widget.kind].icon} size={13} />
            <span>{WIDGET_META[widget.kind].label}</span>
            {editable && (
              <button
                type="button"
                className="nt-widget-menu-button"
                title="Widget options"
                onClick={(event) => {
                  event.stopPropagation();
                  setMenu(menu === widget.id ? null : widget.id);
                }}
              >
                <Icon name="menu" size={13} />
              </button>
            )}
          </header>
          <div className="nt-widget-body">
            <WidgetBody widget={widget} {...props} />
          </div>
          {editable && (
            <>
              <span
                className="nt-resize"
                title="Resize"
                onPointerDown={(event) => {
                  event.stopPropagation();
                  start(event, widget, "resize");
                }}
              />
              {menu === widget.id && (
                <div className="nt-widget-menu" onPointerDown={(event) => event.stopPropagation()}>
                  <button type="button" onClick={() => { props.onRemove(widget.id); setMenu(null); }}>
                    Remove widget
                  </button>
                  {widget.kind === "weather" && (
                    <button type="button" onClick={() => { void refetchWeather(props.onOption, widget); setMenu(null); }}>
                      Refresh weather
                    </button>
                  )}
                </div>
              )}
            </>
          )}
        </section>
        );
      })}
    </div>
  );
}

function refetchWeather(onOption: (id: number, key: string, value: string) => void, widget: Widget) {
  // Clearing the cache key makes the weather widget fetch again on next render.
  onOption(widget.id, "refresh", String(Date.now()));
}

function WidgetBody(props: BoardProps & { widget: Widget }) {
  const { widget } = props;
  switch (widget.kind) {
    case "clock":
      return <ClockWidget />;
    case "date":
      return <DateWidget greeting={widget.options.greeting ?? ""} />;
    case "worldClock":
      return <WorldClockWidget zones={widget.options.zones ?? "Europe/London,Asia/Tokyo,America/New_York"} onChange={(zones) => props.onOption(widget.id, "zones", zones)} editable={props.editable} />;
    case "weather":
      return <WeatherWidget widget={widget} onOption={props.onOption} />;
    case "notes":
      return <NotesWidget widget={widget} onOption={props.onOption} />;
    case "todos":
      return <TodosWidget widget={widget} onOption={props.onOption} />;
    case "calendar":
      return <CalendarWidget />;
    case "bookmarks":
      return <BookmarksWidget bookmarks={props.bookmarks} onOpen={props.onOpen} />;
    case "quickLinks":
      return <QuickLinksWidget widget={widget} onOption={props.onOption} onOpen={props.onOpen} editable={props.editable} />;
    case "recentSites":
      return <RecentWidget sites={props.topSites} onOpen={props.onOpen} />;
    case "systemStats":
      return <SystemWidget />;
    case "battery":
      return <BatteryWidget />;
    default:
      return null;
  }
}

// ------------------------------------------------------------------ clocks

function useNow(intervalMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  const visible = usePageVisible();
  useEffect(() => {
    if (!visible) return;
    // Nothing to show while hidden, and the clock is exact again on return.
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs, visible]);
  return now;
}

function ClockWidget() {
  const now = useNow(1000);
  const date = new Date(now);
  const time = date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const seconds = String(date.getSeconds()).padStart(2, "0");
  return (
    <div className="nt-clock">
      <span className="nt-clock-time">
        {time}
        <span className="nt-clock-seconds">:{seconds}</span>
      </span>
    </div>
  );
}

function DateWidget({ greeting }: { greeting: string }) {
  const now = useNow(30_000);
  const text = new Date(now).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
  return (
    <div className="nt-date">
      <span className="nt-date-line">{text}</span>
      {greeting && <span className="nt-date-greeting">{greeting}</span>}
    </div>
  );
}

function WorldClockWidget({ zones, onChange, editable }: { zones: string; onChange: (zones: string) => void; editable: boolean }) {
  const now = useNow(1000);
  const list = zones.split(",").map((zone) => zone.trim()).filter(Boolean);
  return (
    <div className="nt-world">
      {list.map((zone) => {
        let time = "--:--";
        let label = zone;
        try {
          time = new Date(now).toLocaleTimeString(undefined, { timeZone: zone, hour: "2-digit", minute: "2-digit" });
          label = zone.split("/").pop()?.replace(/_/g, " ") ?? zone;
        } catch {
          time = "bad zone";
        }
        return (
          <div className="nt-world-row" key={zone}>
            <span>{label}</span>
            <strong>{time}</strong>
          </div>
        );
      })}
      {editable && (
        <input
          className="nt-inline-input"
          value={zones}
          spellCheck={false}
          aria-label="Time zones, comma separated"
          onChange={(event) => onChange(event.target.value)}
        />
      )}
    </div>
  );
}

// ----------------------------------------------------------------- weather

function WeatherWidget({ widget, onOption }: { widget: Widget; onOption: (id: number, key: string, value: string) => void }) {
  const [state, setState] = useState<{ status: "idle" | "loading" | "ready" | "error"; data?: WeatherNow; error?: string }>({
    status: "idle",
  });
  const [place, setPlace] = useState(widget.options.place ?? "");
  const placeKey = widget.options.place ?? "";
  const coords = widget.options.coords ?? "";
  const refresh = widget.options.refresh ?? "";

  useEffect(() => {
    if (!coords) {
      setState({ status: "idle" });
      return;
    }
    const [lat, lon] = coords.split(",").map(Number);
    if (!Number.isFinite(lat) || !Number.isFinite(lon)) {
      setState({ status: "error", error: "Saved place is invalid — set it again." });
      return;
    }
    const controller = new AbortController();
    setState((prev) => ({ ...prev, status: "loading" }));
    fetchWeather(lat, lon, placeKey, controller.signal)
      .then((data) => setState({ status: "ready", data }))
      .catch((error: Error) => {
        if (error.name !== "AbortError") setState({ status: "error", error: error.message });
      });
    return () => controller.abort();
  }, [coords, placeKey, refresh]);

  const save = async () => {
    const wanted = place.trim();
    if (!wanted) return;
    setState({ status: "loading" });
    try {
      const found = await geocode(wanted);
      onOption(widget.id, "place", found.name);
      onOption(widget.id, "coords", `${found.latitude},${found.longitude}`);
      onOption(widget.id, "refresh", String(Date.now()));
    } catch (error) {
      setState({ status: "error", error: (error as Error).message });
    }
  };

  const useLocation = () => {
    if (!navigator.geolocation) {
      setState({ status: "error", error: "This system has no location service." });
      return;
    }
    setState({ status: "loading" });
    navigator.geolocation.getCurrentPosition(
      (position) => {
        const { latitude, longitude } = position.coords;
        onOption(widget.id, "place", "My location");
        onOption(widget.id, "coords", `${latitude.toFixed(3)},${longitude.toFixed(3)}`);
        onOption(widget.id, "refresh", String(Date.now()));
      },
      (error) => setState({ status: "error", error: error.message || "Location was refused." }),
      { timeout: 8000 },
    );
  };

  if (!coords) {
    return (
      <div className="nt-weather-setup">
        <input
          className="nt-inline-input"
          placeholder="City, e.g. Lahore"
          value={place}
          onChange={(event) => setPlace(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") void save();
          }}
        />
        <div className="nt-row">
          <button type="button" className="nt-small" onClick={() => void save()} disabled={!place.trim()}>
            Set place
          </button>
          <button type="button" className="nt-small ghost" onClick={useLocation}>
            Use my location
          </button>
        </div>
        {state.status === "error" && <p className="nt-error">{state.error}</p>}
      </div>
    );
  }

  if (state.status === "error") {
    return (
      <div className="nt-weather">
        <p className="nt-error">{state.error}</p>
        <div className="nt-row">
          <button type="button" className="nt-small" onClick={() => onOption(widget.id, "refresh", String(Date.now()))}>
            Try again
          </button>
          <button type="button" className="nt-small ghost" onClick={() => onOption(widget.id, "coords", "")}>
            Change place
          </button>
        </div>
      </div>
    );
  }

  const data = state.data;
  return (
    <div className="nt-weather">
      {data ? (
        <>
          <div className="nt-weather-temp">
            {Math.round(data.temperature)}
            <span>°C</span>
          </div>
          <div className="nt-weather-meta">
            <strong>{weatherLabel(data.code)}</strong>
            <span>{data.place}</span>
            <span>
              feels {Math.round(data.apparent)}° · {Math.round(data.humidity)}% · {Math.round(data.wind)} km/h
            </span>
          </div>
        </>
      ) : (
        <p className="nt-muted">Reading the weather…</p>
      )}
      <button
        type="button"
        className="nt-small ghost"
        onClick={() => {
          setPlace("");
          onOption(widget.id, "coords", "");
        }}
      >
        Change place
      </button>
    </div>
  );
}

// ------------------------------------------------------------- notes, to-dos

function useDebouncedOption(widget: Widget, key: string, onOption: BoardProps["onOption"]) {
  const timer = useRef<number | null>(null);
  const [value, setValue] = useState(widget.options[key] ?? "");
  useEffect(() => setValue(widget.options[key] ?? ""), [widget.options, key]);
  const update = (next: string) => {
    setValue(next);
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => onOption(widget.id, key, next), 350);
  };
  useEffect(() => () => {
    if (timer.current) window.clearTimeout(timer.current);
  }, []);
  return [value, update] as const;
}

function NotesWidget({ widget, onOption }: { widget: Widget; onOption: BoardProps["onOption"] }) {
  const [value, setValue] = useDebouncedOption(widget, "text", onOption);
  return (
    <textarea
      className="nt-notes"
      placeholder="Anything you want to keep…"
      value={value}
      onChange={(event) => setValue(event.target.value)}
      spellCheck={false}
    />
  );
}

interface Todo {
  id: string;
  text: string;
  done: boolean;
}

function parseTodos(raw: string | undefined): Todo[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item): item is Todo => typeof item === "object" && item !== null && typeof (item as Todo).text === "string");
  } catch {
    return [];
  }
}

function TodosWidget({ widget, onOption }: { widget: Widget; onOption: BoardProps["onOption"] }) {
  const todos = useMemo(() => parseTodos(widget.options.items), [widget.options.items]);
  const [draft, setDraft] = useState("");
  const write = (next: Todo[]) => onOption(widget.id, "items", JSON.stringify(next));
  return (
    <div className="nt-todos">
      <ul>
        {todos.map((todo) => (
          <li key={todo.id} className={todo.done ? "done" : ""}>
            <button
              type="button"
              className="nt-tick"
              aria-label={todo.done ? "Mark as not done" : "Mark as done"}
              onClick={() => write(todos.map((item) => (item.id === todo.id ? { ...item, done: !item.done } : item)))}
            >
              {todo.done && <Icon name="check" size={11} />}
            </button>
            <span>{todo.text}</span>
            <button
              type="button"
              className="nt-remove"
              aria-label="Delete"
              onClick={() => write(todos.filter((item) => item.id !== todo.id))}
            >
              <Icon name="close" size={11} />
            </button>
          </li>
        ))}
        {todos.length === 0 && <li className="nt-muted">Nothing to do.</li>}
      </ul>
      <form
        className="nt-todo-add"
        onSubmit={(event) => {
          event.preventDefault();
          const text = draft.trim();
          if (!text) return;
          write([...todos, { id: `${Date.now()}`, text, done: false }]);
          setDraft("");
        }}
      >
        <input value={draft} placeholder="Add a task" onChange={(event) => setDraft(event.target.value)} />
        <button type="submit" aria-label="Add task">
          <Icon name="plus" size={12} />
        </button>
      </form>
    </div>
  );
}

// ---------------------------------------------------------------- calendar

function CalendarWidget() {
  const now = useNow(60_000);
  const today = new Date(now);
  const year = today.getFullYear();
  const month = today.getMonth();
  const first = new Date(year, month, 1);
  const startDay = (first.getDay() + 6) % 7; // Monday first
  const days = new Date(year, month + 1, 0).getDate();
  const cells: (number | null)[] = [
    ...Array.from({ length: startDay }, () => null),
    ...Array.from({ length: days }, (_, index) => index + 1),
  ];
  return (
    <div className="nt-calendar">
      <div className="nt-calendar-title">
        {first.toLocaleDateString(undefined, { month: "long", year: "numeric" })}
      </div>
      <div className="nt-calendar-grid">
        {["M", "T", "W", "T", "F", "S", "S"].map((day, index) => (
          <span key={`${day}${index}`} className="nt-calendar-dow">
            {day}
          </span>
        ))}
        {cells.map((day, index) => (
          <span key={index} className={day === today.getDate() ? "nt-calendar-day today" : "nt-calendar-day"}>
            {day ?? ""}
          </span>
        ))}
      </div>
    </div>
  );
}

// ------------------------------------------------------ bookmarks, links, sites

function flatBookmarks(nodes: BookmarkNode[], out: BookmarkNode[] = [], depth = 0): BookmarkNode[] {
  for (const node of nodes) {
    if (node.url) out.push(node);
    if (node.children && depth < 2) flatBookmarks(node.children, out, depth + 1);
  }
  return out;
}

function BookmarksWidget({ bookmarks, onOpen }: { bookmarks: BookmarkNode[]; onOpen: (url: string) => void }) {
  const items = useMemo(() => flatBookmarks(bookmarks).slice(0, 12), [bookmarks]);
  if (items.length === 0) return <p className="nt-muted">No bookmarks yet.</p>;
  return (
    <ul className="nt-links">
      {items.map((item) => {
        const tile = letterTile(item.url ?? "");
        return (
          <li key={item.id}>
            <a
              href={item.url ?? "#"}
              onClick={(event) => {
                event.preventDefault();
                if (item.url) onOpen(item.url);
              }}
            >
              <span className="nt-tile" style={{ background: tile.color }}>
                {tile.letter}
              </span>
              <span className="nt-link-text">{item.title || hostOf(item.url ?? "")}</span>
            </a>
          </li>
        );
      })}
    </ul>
  );
}

interface QuickLink {
  title: string;
  url: string;
}

function parseLinks(raw: string | undefined): QuickLink[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is QuickLink =>
        typeof item === "object" && item !== null && typeof (item as QuickLink).url === "string",
    );
  } catch {
    return [];
  }
}

function QuickLinksWidget({
  widget,
  onOption,
  onOpen,
  editable,
}: {
  widget: Widget;
  onOption: BoardProps["onOption"];
  onOpen: (url: string) => void;
  editable: boolean;
}) {
  const links = useMemo(() => parseLinks(widget.options.links), [widget.options.links]);
  const [draft, setDraft] = useState({ title: "", url: "" });
  const write = (next: QuickLink[]) => onOption(widget.id, "links", JSON.stringify(next));
  return (
    <div className="nt-quick">
      <div className="nt-quick-grid">
        {links.map((link, index) => (
          <button
            key={`${link.url}-${index}`}
            type="button"
            className="nt-quick-item"
            title={link.url}
            onClick={() => onOpen(link.url)}
            onContextMenu={(event) => {
              if (!editable) return;
              event.preventDefault();
              write(links.filter((_, i) => i !== index));
            }}
          >
            <span className="nt-tile" style={{ background: letterTile(link.url).color }}>
              {letterTile(link.url).letter}
            </span>
            <span>{link.title || hostOf(link.url)}</span>
          </button>
        ))}
        {links.length === 0 && <p className="nt-muted">Right-click here in edit mode to remove; add below.</p>}
      </div>
      {editable && (
        <form
          className="nt-quick-form"
          onSubmit={(event) => {
            event.preventDefault();
            let url = draft.url.trim();
            if (!url) return;
            if (!/^[a-z]+:/i.test(url)) url = `https://${url}`;
            write([...links, { title: draft.title.trim() || hostOf(url), url }]);
            setDraft({ title: "", url: "" });
          }}
        >
          <input placeholder="Name" value={draft.title} onChange={(event) => setDraft({ ...draft, title: event.target.value })} />
          <input placeholder="example.com" value={draft.url} onChange={(event) => setDraft({ ...draft, url: event.target.value })} />
          <button type="submit" className="nt-small">
            Add
          </button>
        </form>
      )}
    </div>
  );
}

function RecentWidget({ sites, onOpen }: { sites: TopSite[]; onOpen: (url: string) => void }) {
  if (sites.length === 0) return <p className="nt-muted">Nothing visited yet.</p>;
  return (
    <ul className="nt-links">
      {sites.slice(0, 8).map((site) => {
        const tile = letterTile(site.url);
        return (
          <li key={site.url}>
            <a
              href={site.url}
              onClick={(event) => {
                event.preventDefault();
                onOpen(site.url);
              }}
            >
              <span className="nt-tile" style={{ background: tile.color }}>
                {tile.letter}
              </span>
              <span className="nt-link-text">{site.title || hostOf(site.url)}</span>
            </a>
          </li>
        );
      })}
    </ul>
  );
}

// ------------------------------------------------------- system and battery

function SystemWidget() {
  const [reading, setReading] = useState<SystemReading | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [supported, setSupported] = useState(true);

  // Only while the page is visible, and five times less often than before: the
  // CPU and memory figures move by a percent or two at most, and every sample is
  // an IPC round trip plus three Windows counters.
  const poll = useCallback(async () => {
    try {
      const result = await query({ type: "systemStats" });
      setReading(result);
      setError(null);
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : String(reason);
      if (/unknown|unsupported|not implemented/i.test(message)) setSupported(false);
      else setError(message);
    }
  }, []);
  useVisiblePoll(poll, 5000, supported);

  if (!supported) {
    return <p className="nt-muted">This build does not report system statistics, so this widget stays empty rather than showing invented numbers.</p>;
  }
  if (error) return <p className="nt-error">{error}</p>;
  if (!reading) return <p className="nt-muted">Reading…</p>;

  const usedPct = reading.memoryTotal > 0 ? (reading.memoryUsed / reading.memoryTotal) * 100 : 0;
  return (
    <div className="nt-sys">
      <Meter label="CPU" value={reading.cpuPercent} text={reading.cpuPercent === null ? "not reported" : `${Math.round(reading.cpuPercent)}%`} />
      <Meter label="Memory" value={usedPct} text={`${gb(reading.memoryUsed)} / ${gb(reading.memoryTotal)} GB`} />
      <div className="nt-sys-row">
        <span>XIRO</span>
        <strong>{reading.processMemory === null ? "—" : `${Math.round(reading.processMemory / (1024 * 1024))} MB`}</strong>
      </div>
      <div className="nt-sys-row">
        <span>Uptime</span>
        <strong>{formatUptime(reading.uptime)}</strong>
      </div>
    </div>
  );
}

function gb(bytes: number): string {
  return (bytes / (1024 * 1024 * 1024)).toFixed(1);
}

function formatUptime(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (hours >= 24) return `${Math.floor(hours / 24)} d ${hours % 24} h`;
  return `${hours} h ${minutes} m`;
}

function Meter({ label, value, text }: { label: string; value: number | null; text: string }) {
  return (
    <div className="nt-meter">
      <div className="nt-meter-head">
        <span>{label}</span>
        <strong>{text}</strong>
      </div>
      <div className="nt-meter-track">
        <div className="nt-meter-fill" style={{ width: `${Math.min(100, Math.max(0, value ?? 0))}%` }} />
      </div>
    </div>
  );
}

interface BatteryLike {
  level: number;
  charging: boolean;
  addEventListener: (type: string, listener: () => void) => void;
}

function BatteryWidget() {
  const [battery, setBattery] = useState<{ level: number; charging: boolean } | null>(null);
  const [unsupported, setUnsupported] = useState(false);

  useEffect(() => {
    const manager = (navigator as Navigator & { getBattery?: () => Promise<BatteryLike> }).getBattery;
    if (!manager) {
      setUnsupported(true);
      return;
    }
    let live = true;
    void manager.call(navigator).then((batteryManager) => {
      if (!live) return;
      const update = () => setBattery({ level: batteryManager.level, charging: batteryManager.charging });
      update();
      batteryManager.addEventListener("levelchange", update);
      batteryManager.addEventListener("chargingchange", update);
    }, () => setUnsupported(true));
    return () => {
      live = false;
    };
  }, []);

  if (unsupported) return <p className="nt-muted">This system does not report a battery.</p>;
  if (!battery) return <p className="nt-muted">Reading…</p>;
  const percent = Math.round(battery.level * 100);
  return (
    <div className="nt-battery">
      <div className="nt-battery-shell">
        <div className="nt-battery-fill" style={{ width: `${percent}%`, background: percent < 20 ? "#ff3b52" : "#3ecf8e" }} />
      </div>
      <div className="nt-battery-row">
        <strong>{percent}%</strong>
        <span>{battery.charging ? "charging" : "on battery"}</span>
      </div>
    </div>
  );
}

export function greetingFor(now: Date): string {
  const hour = now.getHours();
  if (hour < 5) return "Still up?";
  if (hour < 12) return "Good morning";
  if (hour < 18) return "Good afternoon";
  return "Good evening";
}

export function clockText(now: number, zone?: string): string {
  const date = new Date(now);
  if (!zone) return date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  return date.toLocaleTimeString(undefined, { timeZone: zone, hour: "2-digit", minute: "2-digit" });
}

export function offsetLabel(minutes: number): string {
  return minutesToClock(minutes);
}
