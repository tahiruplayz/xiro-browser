import { run } from "../api";
import { Icon } from "../icons";
import type { MenuItem, OverlayEvent } from "../types";
import { choose } from "./choose";

type Item = Extract<MenuItem, { label: string; type?: "item" }>;

async function pick(item: Item) {
  try {
    if (item.command) {
      const result = await choose<unknown>(item.command);
      if (item.event?.kind === "editGroup") {
        run({ type: "toChrome", event: { kind: "editGroup", group: result as number } });
        return;
      }
    } else {
      // The event usually opens another popup in place of this one.
      await choose({ type: "toChrome", event: item.event as OverlayEvent });
      return;
    }
    if (item.event) run({ type: "toChrome", event: item.event as OverlayEvent });
  } catch (e) {
    run({ type: "toChrome", event: { kind: "error", message: String(e) } });
  }
}

export function Menu({ items, width }: { items: MenuItem[]; width?: number }) {
  return (
    <div
      className="menu"
      role="menu"
      style={width ? { width } : undefined}
      tabIndex={-1}
      ref={(element) => element?.focus({ preventScroll: true })}
      onKeyDown={(e) => {
        if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
        e.preventDefault();
        const all = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
        const at = all.indexOf(document.activeElement as HTMLButtonElement);
        const next = at < 0 ? (e.key === "ArrowDown" ? 0 : all.length - 1) : at + (e.key === "ArrowDown" ? 1 : -1);
        all[(next + all.length) % all.length]?.focus();
      }}
    >
      {items.map((item, i) => {
        if (item.type === "separator") return <div key={i} className="separator" role="separator" />;
        if (item.type === "header") {
          return (
            <div key={i} className="menu-header">
              <strong>{item.label}</strong>
              {item.detail && <span>{item.detail}</span>}
            </div>
          );
        }
        if (item.type === "zoom") return <ZoomRow key={i} item={item} />;
        return (
          <button
            key={i}
            type="button"
            role="menuitem"
            className={`menu-item${item.danger ? " danger" : ""}`}
            disabled={item.disabled}
            onClick={() => void pick(item)}
          >
            <span className="menu-icon">
              {item.swatch ? (
                <span className="swatch" style={{ background: item.swatch }} />
              ) : item.icon ? (
                <Icon name={item.icon} size={15} />
              ) : null}
            </span>
            <span className="menu-label">{item.label}</span>
            {item.checked && <Icon name="check" size={14} />}
            {item.shortcut && <span className="shortcut">{item.shortcut}</span>}
          </button>
        );
      })}
    </div>
  );
}

function ZoomRow({ item }: { item: Extract<MenuItem, { type: "zoom" }> }) {
  return (
    <div className="zoom-row">
      <span className="menu-icon">
        <Icon name="zoom" size={15} />
      </span>
      <span className="menu-label">Zoom</span>
      <button
        type="button"
        className="icon-button small"
        aria-label="Zoom out"
        disabled={item.disabled}
        onClick={() => run({ type: "zoomOut", id: item.tab })}
      >
        <Icon name="minus" size={13} />
      </button>
      <button
        type="button"
        className="zoom-value"
        title="Reset zoom"
        disabled={item.disabled}
        onClick={() => run({ type: "zoomReset", id: item.tab })}
      >
        {Math.round(item.zoom * 100)}%
      </button>
      <button
        type="button"
        className="icon-button small"
        aria-label="Zoom in"
        disabled={item.disabled}
        onClick={() => run({ type: "zoomIn", id: item.tab })}
      >
        <Icon name="plus" size={13} />
      </button>
    </div>
  );
}
