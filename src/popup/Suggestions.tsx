import { run } from "../api";
import { Icon, type IconName } from "../icons";
import type { Suggestion, TabId } from "../types";

const ICONS: Record<Suggestion["kind"], IconName> = {
  search: "search",
  address: "globe",
  history: "history",
  bookmark: "star",
  tab: "window",
};

interface Props {
  items: Suggestion[];
  selected: number;
  width: number;
  tab: TabId;
}

export function Suggestions({ items, selected, width, tab }: Props) {
  const pick = (item: Suggestion, background: boolean) => {
    if (item.kind === "tab" && item.tab !== undefined) run({ type: "activateTab", id: item.tab });
    else if (background) run({ type: "open", url: item.url, disposition: "backgroundTab" });
    else run({ type: "navigate", id: tab, input: item.url });
  };

  return (
    <div className="suggestions" role="listbox" style={{ width }}>
      {items.map((item, i) => (
        <div
          key={`${item.kind}:${item.url}:${item.tab ?? ""}`}
          role="option"
          aria-selected={i === selected}
          className="suggestion"
          // mousedown: the window UI closes the popup when it loses focus.
          onMouseDown={(e) => {
            e.preventDefault();
            pick(item, e.button === 1);
          }}
        >
          <Icon name={ICONS[item.kind]} size={15} />
          <span className="suggestion-title">{item.title || item.url}</span>
          <span className="suggestion-detail">
            {item.kind === "search" ? "Search" : item.kind === "tab" ? "Switch to tab" : item.url}
          </span>
        </div>
      ))}
    </div>
  );
}
