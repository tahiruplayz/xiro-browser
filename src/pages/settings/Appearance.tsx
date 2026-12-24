import type { Settings, ToolbarButtonName } from "../../types";
import { Icon } from "../../icons";
import { Group, Select, Toggle, type SectionProps } from "./controls";

const BUTTONS: { id: ToolbarButtonName; label: string }[] = [
  { id: "back", label: "Back" },
  { id: "forward", label: "Forward" },
  { id: "reload", label: "Reload and stop" },
  { id: "home", label: "Home" },
  { id: "downloads", label: "Downloads" },
  { id: "profile", label: "Profile" },
  { id: "menu", label: "Menu" },
];

function ToolbarEditor({ settings, patch }: Pick<SectionProps, "settings" | "patch">) {
  const order = settings.toolbarButtons;
  const move = (index: number, by: number) => {
    const next = [...order];
    const target = index + by;
    if (target < 0 || target >= BUTTONS.length) return;
    const item = next[index];
    const displaced = next[target];
    if (item === undefined || displaced === undefined) return;
    next[index] = displaced;
    next[target] = item;
    patch({ toolbarButtons: next });
  };

  const toggle = (id: ToolbarButtonName, shown: boolean) => {
    if (shown) {
      patch({ toolbarButtons: [...order, id] });
    } else {
      patch({ toolbarButtons: order.filter((button) => button !== id) });
    }
  };

  return (
    <Group title="Toolbar buttons">
      <p className="setting-detail block">
        The address bar is always shown. Everything else can be turned off or moved.
      </p>
      {BUTTONS.map((button) => {
        const index = order.indexOf(button.id);
        const shown = index >= 0;
        return (
          <div className="toolbar-row" key={button.id}>
            <label className="toolbar-toggle">
              <input type="checkbox" checked={shown} onChange={(event) => toggle(button.id, event.target.checked)} />
              <span>{button.label}</span>
            </label>
            <div className="toolbar-move">
              <button
                type="button"
                className="icon-button"
                aria-label={`Move ${button.label} up`}
                disabled={!shown || index <= 0}
                onClick={() => move(index, -1)}
              >
                <Icon name="chevronUp" size={13} />
              </button>
              <button
                type="button"
                className="icon-button"
                aria-label={`Move ${button.label} down`}
                disabled={!shown || index === -1 || index >= order.length - 1}
                onClick={() => move(index, 1)}
              >
                <Icon name="chevronDown" size={13} />
              </button>
            </div>
          </div>
        );
      })}
      <div className="toolbar-actions">
        <button type="button" className="button" onClick={() => patch({ toolbarButtons: BUTTONS.map((b) => b.id) })}>
          Put them all back
        </button>
      </div>
    </Group>
  );
}

export function Appearance({ settings, patch }: SectionProps) {
  return (
    <>
      <Group title="Theme">
        <Select
          label="Colour scheme"
          detail="Private windows are always dark."
          value={settings.colorScheme}
          options={[
            ["system", "Follow Windows"],
            ["light", "Light"],
            ["dark", "Dark"],
          ]}
          onChange={(colorScheme) => patch({ colorScheme })}
        />
        <Toggle
          label="Reduce motion"
          detail="Turns off animations in XIRO's own interface."
          checked={settings.reduceMotion}
          onChange={(reduceMotion) => patch({ reduceMotion })}
        />
      </Group>
      <Group title="Window">
        <Toggle
          label="Window buttons on the left"
          detail="Round close, minimise and maximise buttons on the left side."
          checked={settings.windowButtonsLeft}
          onChange={(windowButtonsLeft) => patch({ windowButtonsLeft })}
        />
        <Toggle
          label="Show the bookmarks bar"
          detail="Ctrl+Shift+B"
          checked={settings.showBookmarksBar}
          onChange={(showBookmarksBar) => patch({ showBookmarksBar })}
        />
        <Toggle
          label="Vertical tabs"
          detail="Tabs down the left edge instead of across the top. Web pages are inset so nothing hides behind them."
          checked={settings.verticalTabs}
          onChange={(verticalTabs) => patch({ verticalTabs })}
        />
      </Group>
      <ToolbarEditor settings={settings as Settings} patch={patch} />
    </>
  );
}
