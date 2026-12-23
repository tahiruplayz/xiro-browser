import { Fragment, useEffect, useLayoutEffect, useRef, type CSSProperties, type PointerEvent } from "react";
import { run } from "../api";
import { Icon, Logo, type IconName } from "../icons";
import { GROUP_COLORS, type Group, type Snapshot, type Tab } from "../types";
import { parseInternal, rectOf, tabLabel } from "../util";
import { tabMenu } from "./menus";
import type { OverlayController } from "./useOverlay";

const PAGE_ICONS: Record<string, IconName> = {
  history: "history",
  bookmarks: "bookmark",
  downloads: "download",
  settings: "settings",
};

function TabIcon({ tab }: { tab: Tab }) {
  const internal = parseInternal(tab.url);
  if (tab.status.kind === "crashed") return <Icon name="crash" />;
  if (tab.loading) return <span className="spinner" aria-label="Loading" />;
  if (internal) return internal.page === "newtab" ? <Logo size={15} /> : <Icon name={PAGE_ICONS[internal.page]} />;
  if (tab.favicon) return <img className="favicon" src={tab.favicon} alt="" draggable={false} />;
  return <Icon name="globe" />;
}

interface Drag {
  id: number;
  index: number;
  startX: number;
  startY: number;
  moved: boolean;
  target: number;
  elements: HTMLElement[];
  centers: number[];
  width: number;
}

interface Props {
  snapshot: Snapshot;
  overlay: OverlayController;
  onEditGroup: (group: Group) => void;
}

export function TabStrip({ snapshot, overlay, onEditGroup }: Props) {
  const strip = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const groups = new Map(snapshot.groups.map((g) => [g.id, g]));

  useEffect(() => {
    const selected = strip.current?.querySelector('[aria-selected="true"]');
    selected?.scrollIntoView({ inline: "nearest", block: "nearest" });
  }, [snapshot.active, snapshot.tabs.length]);

  // After a move the engine sends the new order: drop the drag offsets then.
  useLayoutEffect(() => {
    if (!drag.current) clearOffsets(strip.current);
  }, [snapshot.tabs]);

  const openMenu = (tab: Tab, x: number, y: number) => {
    overlay.show(`menu:tab:${tab.id}`, { x, y, width: 0, height: 0 }, { kind: "menu", items: tabMenu(snapshot, tab) }, {
      focus: true,
    });
  };

  const startDrag = (e: PointerEvent<HTMLDivElement>, tab: Tab, index: number) => {
    if (e.button !== 0 || snapshot.tabs.length < 2) return;
    const elements = [...(strip.current?.querySelectorAll<HTMLElement>("[role=tab]") ?? [])];
    const rects = elements.map((el) => el.getBoundingClientRect());
    drag.current = {
      id: tab.id,
      index,
      startX: e.clientX,
      startY: e.clientY,
      moved: false,
      target: index,
      elements,
      // Tabs of collapsed groups are not drawn; NaN keeps them out of the way.
      centers: rects.map((r) => (r.width ? r.x + r.width / 2 : NaN)),
      width: rects[index]?.width ?? 0,
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("pointercancel", onCancel, { once: true });
  };

  const onMove = (e: globalThis.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.startX;
    if (!d.moved && Math.abs(dx) < 6 && Math.abs(e.clientY - d.startY) < 14) return;
    d.moved = true;
    const element = d.elements[d.index];
    element.classList.add("dragging");
    element.style.transform = `translateX(${dx}px)`;
    const center = d.centers[d.index] + dx;
    let target = d.index;
    d.centers.forEach((c, i) => {
      if (i < d.index && center < c) target = Math.min(target, i);
      if (i > d.index && center > c) target = Math.max(target, i);
    });
    d.target = target;
    d.elements.forEach((el, i) => {
      if (i === d.index) return;
      let shift = 0;
      if (i > d.index && i <= target) shift = -d.width;
      if (i < d.index && i >= target) shift = d.width;
      el.classList.add("shifting");
      el.style.transform = shift ? `translateX(${shift}px)` : "";
    });
  };

  const finish = () => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onCancel);
    const d = drag.current;
    drag.current = null;
    return d;
  };

  const onCancel = () => {
    finish();
    clearOffsets(strip.current);
  };

  const onUp = (e: globalThis.PointerEvent) => {
    const d = finish();
    if (!d?.moved) return;
    const bottom = strip.current?.getBoundingClientRect().bottom ?? 40;
    if (e.clientY > bottom + 70) {
      clearOffsets(strip.current);
      run({ type: "moveTabToNewWindow", id: d.id });
    } else if (d.target !== d.index) {
      run({ type: "moveTab", id: d.id, index: d.target });
      window.setTimeout(() => clearOffsets(strip.current), 300);
    } else {
      clearOffsets(strip.current);
    }
  };

  let previous: number | null = null;
  return (
    <div
      className="tabstrip"
      role="tablist"
      ref={strip}
      data-tauri-drag-region
      onWheel={(e) => {
        if (strip.current) strip.current.scrollLeft += e.deltaY + e.deltaX;
      }}
    >
      {snapshot.tabs.map((tab, index) => {
        const group = tab.group === null ? undefined : groups.get(tab.group);
        const startsGroup = group !== undefined && tab.group !== previous;
        previous = tab.group;
        const selected = tab.id === snapshot.active;
        const classes = [
          "tab",
          tab.pinned && "pinned",
          group && "grouped",
          group?.collapsed && !selected && "collapsed",
          tab.asleep && "asleep",
        ]
          .filter(Boolean)
          .join(" ");
        const label = tabLabel(tab);
        const style = group ? ({ "--group": GROUP_COLORS[group.color] } as CSSProperties) : undefined;
        return (
          <Fragment key={tab.id}>
            {startsGroup && (
              <button
                className={`group-chip${group.name ? "" : " unnamed"}`}
                style={style}
                data-group={group.id}
                title={group.collapsed ? "Expand group" : "Collapse group"}
                onClick={() => run({ type: "updateGroup", group: group.id, collapsed: !group.collapsed })}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onEditGroup(group);
                }}
              >
                {group.name && <span>{group.name}</span>}
              </button>
            )}
            <div
              role="tab"
              aria-selected={selected}
              className={classes}
              style={style}
              data-tab={tab.id}
              title={tab.url && tab.url !== label ? `${label}\n${tab.url}` : label}
              onMouseDown={(e) => {
                if (e.button === 0 && !selected) run({ type: "activateTab", id: tab.id });
                if (e.button === 1) e.preventDefault();
              }}
              onAuxClick={(e) => {
                if (e.button === 1) run({ type: "closeTab", id: tab.id });
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                openMenu(tab, e.clientX, e.clientY);
              }}
              onPointerDown={(e) => startDrag(e, tab, index)}
            >
              <span className="tab-icon">
                <TabIcon tab={tab} />
              </span>
              <span className="tab-title">{label}</span>
              {(tab.audible || tab.muted) && (
                <button
                  className="tab-audio"
                  aria-label={tab.muted ? "Unmute tab" : "Mute tab"}
                  title={tab.muted ? "Unmute tab" : "Mute tab"}
                  onPointerDown={(e) => e.stopPropagation()}
                  onMouseDown={(e) => e.stopPropagation()}
                  onClick={() => run({ type: "muteTab", id: tab.id, muted: !tab.muted })}
                >
                  <Icon name={tab.muted ? "mute" : "volume"} size={13} />
                </button>
              )}
              {!tab.pinned && (
                <button
                  className="tab-close"
                  aria-label="Close tab"
                  title="Close tab (Ctrl+W)"
                  onPointerDown={(e) => e.stopPropagation()}
                  onMouseDown={(e) => e.stopPropagation()}
                  onClick={() => run({ type: "closeTab", id: tab.id })}
                >
                  <Icon name="close" size={13} />
                </button>
              )}
            </div>
          </Fragment>
        );
      })}
      <button
        className="icon-button small new-tab"
        aria-label="New tab"
        title="New tab (Ctrl+T)"
        onClick={() => run({ type: "newTab" })}
      >
        <Icon name="plus" />
      </button>
    </div>
  );
}

function clearOffsets(strip: HTMLElement | null) {
  strip?.querySelectorAll<HTMLElement>("[role=tab]").forEach((el) => {
    el.classList.remove("dragging", "shifting");
    el.style.transform = "";
  });
}

export function groupAnchor(group: Group) {
  const chip = document.querySelector(`[data-group="${group.id}"]`);
  return chip ? rectOf(chip) : { x: 80, y: 6, width: 0, height: 32 };
}
