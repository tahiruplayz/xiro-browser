// Tabs down the left edge. The browser reserves this width out of the page area
// (the UI reports it with `setChromeInset`), so web content never hides behind it.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { run } from "../api";
import { Icon, Logo, type IconName } from "../icons";
import { GROUP_COLORS, type Group, type Snapshot, type Tab } from "../types";
import { parseInternal, tabLabel } from "../util";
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
  if (tab.status.kind === "crashed") return <Icon name="crash" size={14} />;
  if (tab.loading) return <span className="spinner" aria-label="Loading" />;
  if (internal) return internal.page === "newtab" ? <Logo size={14} /> : <Icon name={PAGE_ICONS[internal.page]} size={14} />;
  if (tab.favicon) return <img className="favicon" src={tab.favicon} alt="" draggable={false} />;
  return <Icon name="globe" size={14} />;
}

interface Props {
  snapshot: Snapshot;
  overlay: OverlayController;
  onEditGroup: (group: Group) => void;
}

interface DragState {
  id: number;
  size: number;
  order: number[];
  moved: boolean;
}

export function VerticalTabs({ snapshot, overlay, onEditGroup }: Props) {
  const list = useRef<HTMLDivElement>(null);
  const drag = useRef<DragState | null>(null);
  const [dragging, setDragging] = useState<number | null>(null);
  const groups = new Map(snapshot.groups.map((g) => [g.id, g]));

  useEffect(() => {
    const selected = list.current?.querySelector('[aria-selected="true"]');
    selected?.scrollIntoView({ block: "nearest" });
  }, [snapshot.active, snapshot.tabs.length]);

  const openMenu = (tab: Tab, element: HTMLElement) => {
    const rect = element.getBoundingClientRect();
    overlay.show(
      `menu:tab:${tab.id}`,
      { x: rect.left, y: rect.bottom, width: 0, height: 0 },
      { kind: "menu", items: tabMenu(snapshot, tab) },
      { focus: true, align: "left" },
    );
  };

  // Reordering: the tab under the pointer decides the destination index.
  const startDrag = (event: React.PointerEvent, tab: Tab) => {
    if (event.button !== 0) return;
    const element = event.currentTarget as HTMLElement;
    const rows = [...(list.current?.querySelectorAll<HTMLElement>("[data-tab-id]") ?? [])];
    const size = rows[0]?.getBoundingClientRect().height ?? 34;
    drag.current = {
      id: tab.id,
      size,
      order: rows.map((row) => Number(row.dataset.tabId)),
      moved: false,
    };
    element.setPointerCapture(event.pointerId);
    setDragging(tab.id);
  };

  useLayoutEffect(() => {
    const onMove = (event: PointerEvent) => {
      const state = drag.current;
      if (!state) return;
      state.moved = true;
      const rows = [...(list.current?.querySelectorAll<HTMLElement>("[data-tab-id]") ?? [])];
      const over = rows.findIndex((row) => {
        const rect = row.getBoundingClientRect();
        return event.clientY >= rect.top && event.clientY <= rect.bottom;
      });
      if (over >= 0 && state.order[over] !== state.id) {
        run({ type: "moveTab", id: state.id, index: over });
      }
    };
    const onUp = () => {
      if (!drag.current) return;
      drag.current = null;
      setDragging(null);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
  }, []);

  const pinned = snapshot.tabs.filter((tab) => tab.pinned);
  const rest = snapshot.tabs.filter((tab) => !tab.pinned);

  const row = (tab: Tab, pinnedRow: boolean) => {
    const group = tab.group === null ? null : groups.get(tab.group) ?? null;
    const colour = group ? GROUP_COLORS[group.color] : null;
    return (
      <div
        key={tab.id}
        data-tab-id={tab.id}
        role="tab"
        aria-selected={tab.id === snapshot.active}
        className={[
          "vtab",
          pinnedRow ? "pinned" : "",
          tab.id === snapshot.active ? "active" : "",
          dragging === tab.id ? "dragging" : "",
          tab.status.kind === "crashed" ? "crashed" : "",
        ]
          .filter(Boolean)
          .join(" ")}
        title={tab.title || tab.url}
        style={colour ? { boxShadow: `inset 3px 0 0 ${colour}` } : undefined}
        onPointerDown={(event) => startDrag(event, tab)}
        onClick={() => run({ type: "activateTab", id: tab.id })}
        onAuxClick={(event) => {
          if (event.button === 1) run({ type: "closeTab", id: tab.id });
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          openMenu(tab, event.currentTarget);
        }}
      >
        <span className="vtab-icon">
          <TabIcon tab={tab} />
        </span>
        <span className="vtab-title">{tabLabel(tab)}</span>
        {tab.audible && <Icon name={tab.muted ? "mute" : "volume"} size={12} />}
        {pinnedRow && <Icon name="pin" size={11} />}
        <button
          type="button"
          className="vtab-close"
          aria-label={`Close ${tabLabel(tab)}`}
          onPointerDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.stopPropagation();
            run({ type: "closeTab", id: tab.id });
          }}
        >
          <Icon name="close" size={11} />
        </button>
      </div>
    );
  };

  return (
    <nav className="vtabs" aria-label="Tabs" ref={list}>
      <div className="vtabs-head">
        <button
          type="button"
          className="icon-button"
          aria-label="New tab"
          title="New tab (Ctrl+T)"
          onClick={() => run({ type: "newTab" })}
        >
          <Icon name="plus" size={15} />
        </button>
        <button
          type="button"
          className="vtabs-group"
          aria-label="New tab group"
          title="New group from this tab"
          onClick={() => {
            if (snapshot.active !== null) run({ type: "groupTab", id: snapshot.active });
          }}
        >
          <Icon name="folder" size={14} />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="Tab list"
          title="All tabs"
          onClick={(event) => {
            const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
            overlay.show(
              "searchTabs",
              { x: rect.left, y: rect.bottom, width: 0, height: 0 },
              { kind: "menu", items: tabMenu(snapshot, snapshot.tabs.find((t) => t.id === snapshot.active) ?? snapshot.tabs[0]) },
              { focus: true, align: "left" },
            );
          }}
        >
          <Icon name="chevronDown" size={14} />
        </button>
      </div>

      <div className="vtabs-list">
        {pinned.map((tab) => row(tab, true))}
        {pinned.length > 0 && rest.length > 0 && <div className="vtabs-separator" />}
        {rest.map((tab) => row(tab, false))}
      </div>

      <div className="vtabs-foot">
        {snapshot.groups.length > 0 && (
          <button
            type="button"
            className="vtabs-group-button"
            onClick={() => {
              const first = snapshot.groups[0];
              if (first) onEditGroup(first);
            }}
            title="Edit the first tab group"
          >
            <span className="dot" style={{ background: GROUP_COLORS[snapshot.groups[0]?.color ?? "grey"] }} />
            {snapshot.groups.length} group{snapshot.groups.length === 1 ? "" : "s"}
          </button>
        )}
      </div>
    </nav>
  );
}
